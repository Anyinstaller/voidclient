use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::aip::{self, CONNECT_TIMEOUT_SECONDS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipeError {
    Closed(String),
    Io(String),
}

impl PipeError {
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Closed(_))
    }
}

impl fmt::Display for PipeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed(message) | Self::Io(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for PipeError {}

#[cfg(target_os = "windows")]
mod windows_pipe {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_INVALID_HANDLE,
        ERROR_IO_PENDING, ERROR_PATH_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED,
        GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    use super::*;

    const IO_TIMEOUT: Duration = Duration::from_secs(30);

    pub struct WinPipe {
        handle: HANDLE,
    }

    struct OwnedEvent(HANDLE);

    impl OwnedEvent {
        fn new() -> Result<Self, PipeError> {
            let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if handle.is_null() {
                Err(last_pipe_error("CreateEventW"))
            } else {
                Ok(Self(handle))
            }
        }
    }

    impl Drop for OwnedEvent {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    impl WinPipe {
        pub fn connect(pipe_name: &str, stop: &AtomicBool) -> Result<Self, PipeError> {
            let path = aip::pipe_path(pipe_name).map_err(|error| PipeError::Io(error.0))?;
            let wide: Vec<u16> = std::ffi::OsStr::new(&path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let deadline = Instant::now() + Duration::from_secs_f64(CONNECT_TIMEOUT_SECONDS);
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Err(PipeError::Closed("connection cancelled".to_owned()));
                }
                let handle = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL
                            | FILE_FLAG_OVERLAPPED
                            | SECURITY_SQOS_PRESENT
                            | SECURITY_IDENTIFICATION,
                        std::ptr::null_mut(),
                    )
                };
                if handle != INVALID_HANDLE_VALUE {
                    return Ok(Self { handle });
                }

                let error = std::io::Error::last_os_error();
                let code = error.raw_os_error().unwrap_or(0) as u32;
                if !matches!(
                    code,
                    ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND
                ) {
                    return Err(PipeError::Io(format!(
                        "CreateFileW failed with Windows error {code}"
                    )));
                }
                if Instant::now() >= deadline {
                    return Err(PipeError::Io(format!(
                        "timed out waiting for named pipe {path}"
                    )));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }

        pub fn peek_available(&self) -> Result<u32, PipeError> {
            let mut available = 0u32;
            let ok = unsafe {
                PeekNamedPipe(
                    self.handle,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut available,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(last_pipe_error("PeekNamedPipe"));
            }
            Ok(available)
        }

        pub fn read_available(&self, maximum: usize) -> Result<Vec<u8>, PipeError> {
            let available = self.peek_available()? as usize;
            if available == 0 {
                return Ok(Vec::new());
            }
            let size = available.min(maximum);
            let mut buffer = vec![0u8; size];
            let event = OwnedEvent::new()?;
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            let mut immediate = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buffer.as_mut_ptr(),
                    size as u32,
                    &mut immediate,
                    &mut overlapped,
                )
            };
            let read = if ok != 0 {
                immediate
            } else {
                let error = std::io::Error::last_os_error();
                let code = error.raw_os_error().unwrap_or(0) as u32;
                if code != ERROR_IO_PENDING {
                    return Err(last_pipe_error("ReadFile"));
                }
                if !wait_for_event(event.0, IO_TIMEOUT)? {
                    cancel_and_reap(self.handle, &overlapped);
                    return Err(PipeError::Io("named pipe read timed out".to_owned()));
                }
                completed_bytes(self.handle, &overlapped)?
            };
            if read == 0 {
                return Err(PipeError::Closed("named pipe closed".to_owned()));
            }
            buffer.truncate(read as usize);
            Ok(buffer)
        }

        pub fn write_all(&self, data: &[u8]) -> Result<(), PipeError> {
            let deadline = Instant::now() + IO_TIMEOUT;
            let mut offset = 0;
            while offset < data.len() {
                let remaining = &data[offset..];
                let event = OwnedEvent::new()?;
                let mut overlapped = OVERLAPPED {
                    hEvent: event.0,
                    ..Default::default()
                };
                let mut immediate = 0u32;
                let ok = unsafe {
                    WriteFile(
                        self.handle,
                        remaining.as_ptr(),
                        remaining.len() as u32,
                        &mut immediate,
                        &mut overlapped,
                    )
                };
                let written = if ok != 0 {
                    immediate
                } else {
                    let error = std::io::Error::last_os_error();
                    let code = error.raw_os_error().unwrap_or(0) as u32;
                    if code != ERROR_IO_PENDING {
                        return Err(last_pipe_error("WriteFile"));
                    }
                    let timeout = deadline.saturating_duration_since(Instant::now());
                    if timeout.is_zero() || !wait_for_event(event.0, timeout)? {
                        cancel_and_reap(self.handle, &overlapped);
                        return Err(PipeError::Io("named pipe write timed out".to_owned()));
                    }
                    completed_bytes(self.handle, &overlapped)?
                };
                if written == 0 {
                    return Err(PipeError::Io("pipe write made no progress".to_owned()));
                }
                offset += written as usize;
            }
            Ok(())
        }
    }

    impl Drop for WinPipe {
        fn drop(&mut self) {
            if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    fn wait_for_event(event: HANDLE, timeout: Duration) -> Result<bool, PipeError> {
        let millis = timeout.as_millis().min(u32::MAX as u128) as u32;
        match unsafe { WaitForSingleObject(event, millis) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(last_pipe_error("WaitForSingleObject")),
        }
    }

    fn completed_bytes(handle: HANDLE, overlapped: &OVERLAPPED) -> Result<u32, PipeError> {
        let mut transferred = 0u32;
        let ok = unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, 0) };
        if ok == 0 {
            return Err(last_pipe_error("GetOverlappedResult"));
        }
        Ok(transferred)
    }

    fn cancel_and_reap(handle: HANDLE, overlapped: &OVERLAPPED) {
        unsafe {
            let _ = CancelIoEx(handle, overlapped);
            let mut transferred = 0u32;
            let _ = GetOverlappedResult(handle, overlapped, &mut transferred, 1);
        }
    }

    fn last_pipe_error(operation: &str) -> PipeError {
        let error = std::io::Error::last_os_error();
        let code = error.raw_os_error().unwrap_or(0) as u32;
        if matches!(
            code,
            ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_INVALID_HANDLE
        ) {
            PipeError::Closed("named pipe closed".to_owned())
        } else {
            PipeError::Io(format!("{operation} failed with Windows error {code}"))
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows_pipe::WinPipe;

#[cfg(not(target_os = "windows"))]
pub struct WinPipe;

#[cfg(not(target_os = "windows"))]
impl WinPipe {
    pub fn connect(_: &str, _: &AtomicBool) -> Result<Self, PipeError> {
        Err(PipeError::Io(
            "AIP named pipes are only supported on Windows".to_owned(),
        ))
    }

    pub fn peek_available(&self) -> Result<u32, PipeError> {
        Ok(0)
    }

    pub fn read_available(&self, _: usize) -> Result<Vec<u8>, PipeError> {
        Ok(Vec::new())
    }

    pub fn write_all(&self, _: &[u8]) -> Result<(), PipeError> {
        Ok(())
    }
}
