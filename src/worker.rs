use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

use rune::Waker;

use crate::aip::{
    self, FrameBuffer, InstallFinished, InstallOperation, InstallProgress, InstallState,
};
use crate::transport::{PipeError, WinPipe};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendEvent {
    Connected,
    ConnectionFailed(String),
    Fatal(String),
    Progress(InstallProgress),
    InstallState(InstallState),
    InstallFinished {
        success: bool,
        error: String,
        operation: Option<InstallOperation>,
    },
    ReadyToExitSent,
    ReadyToExitFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendCommand {
    QueryInstallState {
        location: String,
    },
    StartInstall {
        location: String,
        start_menu: bool,
        desktop_shortcut: bool,
    },
    ReadyToExit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Incoming {
    Progress(InstallProgress),
    State(InstallState),
    Finished(InstallFinished),
    Ignore,
}

pub fn start(
    pipe_name: String,
    commands: Receiver<BackendCommand>,
    events: Sender<BackendEvent>,
    waker: Waker,
) {
    let _ = std::thread::Builder::new()
        .name("voidclient-aip".to_owned())
        .spawn(move || run(&pipe_name, &commands, &events, &waker));
}

fn run(
    pipe_name: &str,
    commands: &Receiver<BackendCommand>,
    events: &Sender<BackendEvent>,
    waker: &Waker,
) {
    let stop = AtomicBool::new(false);
    let pipe = match WinPipe::connect(pipe_name, &stop) {
        Ok(pipe) => pipe,
        Err(error) => {
            emit(
                events,
                waker,
                BackendEvent::ConnectionFailed(error.to_string()),
            );
            return;
        }
    };
    emit(events, waker, BackendEvent::Connected);

    let mut frames = FrameBuffer::default();
    let mut install_finished = false;
    loop {
        if !drain_commands(commands, &pipe, events, waker) {
            return;
        }

        let available = match pipe.peek_available() {
            Ok(available) => available,
            Err(error) => {
                report_disconnect(error, install_finished, events, waker);
                return;
            }
        };
        if available == 0 {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        let data = match pipe.read_available(64 * 1024) {
            Ok(data) => data,
            Err(error) => {
                report_disconnect(error, install_finished, events, waker);
                return;
            }
        };
        let messages = match frames.feed(&data) {
            Ok(messages) => messages,
            Err(error) => {
                if !install_finished {
                    emit(events, waker, BackendEvent::Fatal(error.0));
                }
                return;
            }
        };
        for message in messages {
            match decode(&message) {
                Ok(Incoming::Progress(progress)) => {
                    emit(events, waker, BackendEvent::Progress(progress));
                }
                Ok(Incoming::State(state)) => {
                    emit(events, waker, BackendEvent::InstallState(state));
                }
                Ok(Incoming::Finished(finished)) => {
                    install_finished = true;
                    emit(
                        events,
                        waker,
                        BackendEvent::InstallFinished {
                            success: finished.success,
                            error: finished.error,
                            operation: finished.operation,
                        },
                    );
                }
                Ok(Incoming::Ignore) => {}
                Err(error) => {
                    emit(events, waker, BackendEvent::Fatal(error.0));
                    return;
                }
            }
        }
    }
}

fn drain_commands(
    commands: &Receiver<BackendCommand>,
    pipe: &WinPipe,
    events: &Sender<BackendEvent>,
    waker: &Waker,
) -> bool {
    loop {
        match commands.try_recv() {
            Ok(BackendCommand::QueryInstallState { location }) => {
                let payload = match aip::query_install_state_payload(&location) {
                    Ok(payload) => payload,
                    Err(error) => {
                        emit(events, waker, BackendEvent::Fatal(error.0));
                        return false;
                    }
                };
                if let Err(error) = pipe.write_all(&payload) {
                    emit(events, waker, BackendEvent::Fatal(error.to_string()));
                    return false;
                }
            }
            Ok(BackendCommand::StartInstall {
                location,
                start_menu,
                desktop_shortcut,
            }) => {
                let payload = match aip::settings_payload(&location, start_menu, desktop_shortcut) {
                    Ok(payload) => payload,
                    Err(error) => {
                        emit(events, waker, BackendEvent::Fatal(error.0));
                        return false;
                    }
                };
                if let Err(error) = pipe.write_all(&payload) {
                    emit(events, waker, BackendEvent::Fatal(error.to_string()));
                    return false;
                }
            }
            Ok(BackendCommand::ReadyToExit) => {
                let payload = match aip::ready_to_exit_payload() {
                    Ok(payload) => payload,
                    Err(error) => {
                        emit(events, waker, BackendEvent::ReadyToExitFailed(error.0));
                        return false;
                    }
                };
                match pipe.write_all(&payload) {
                    Ok(()) => emit(events, waker, BackendEvent::ReadyToExitSent),
                    Err(error) => emit(
                        events,
                        waker,
                        BackendEvent::ReadyToExitFailed(error.to_string()),
                    ),
                }
                return false;
            }
            Err(TryRecvError::Disconnected) => return false,
            Err(TryRecvError::Empty) => return true,
        }
    }
}

fn decode(message: &aip::Message) -> Result<Incoming, aip::AipError> {
    match message.get("type").and_then(toml::Value::as_str) {
        Some("installProgress") => {
            Ok(aip::parse_progress(message).map_or(Incoming::Ignore, Incoming::Progress))
        }
        Some("installState") => {
            Ok(aip::parse_install_state(message).map_or(Incoming::Ignore, Incoming::State))
        }
        Some("installFinished") => Ok(Incoming::Finished(aip::parse_install_finished(message)?)),
        Some(_) | None => Ok(Incoming::Ignore),
    }
}

fn report_disconnect(
    error: PipeError,
    install_finished: bool,
    events: &Sender<BackendEvent>,
    waker: &Waker,
) {
    if !install_finished {
        let message = if error.is_closed() {
            "the installer service disconnected unexpectedly".to_owned()
        } else {
            error.to_string()
        };
        emit(events, waker, BackendEvent::Fatal(message));
    }
}

fn emit(events: &Sender<BackendEvent>, waker: &Waker, event: BackendEvent) {
    let _ = events.send(event);
    waker();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn worker_round_trips_a_real_named_pipe() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::sync::Arc;
        use std::sync::mpsc;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        use windows_sys::Win32::Foundation::{
            CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
        };
        use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
        use windows_sys::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
        };

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("aip-{nonce:032x}-client");
        let pipe_path = aip::pipe_path(&name).unwrap();
        let server_path = pipe_path.clone();
        let server = std::thread::spawn(move || {
            let wide: Vec<u16> = OsStr::new(&server_path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let handle = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    1024 * 1024,
                    1024 * 1024,
                    0,
                    std::ptr::null(),
                )
            };
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
            if connected == 0 {
                assert_eq!(
                    std::io::Error::last_os_error().raw_os_error(),
                    Some(ERROR_PIPE_CONNECTED as i32)
                );
            }

            let mut frames = FrameBuffer::default();
            let mut requests = Vec::new();
            while requests.len() < 4 {
                let mut buffer = vec![0u8; 64 * 1024];
                let mut read = 0u32;
                assert_ne!(
                    unsafe {
                        ReadFile(
                            handle,
                            buffer.as_mut_ptr(),
                            buffer.len() as u32,
                            &mut read,
                            std::ptr::null_mut(),
                        )
                    },
                    0
                );
                let mut next = frames.feed(&buffer[..read as usize]).unwrap();
                requests.append(&mut next);
            }
            assert_eq!(requests[3]["type"].as_str(), Some("startInstall"));

            let mut response = aip::encode_frame(
                b"type = \"installProgress\"\nstage = \"extracting\"\npercent = 37\ncurrent = 370\ntotal = 1000\n",
            )
            .unwrap();
            response.extend(
                aip::encode_frame(b"type = \"installFinished\"\nsuccess = true\n").unwrap(),
            );
            let mut written = 0u32;
            assert_ne!(
                unsafe {
                    WriteFile(
                        handle,
                        response.as_ptr(),
                        response.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    )
                },
                0
            );

            let mut replies = FrameBuffer::default();
            let mut ready = Vec::new();
            while ready.is_empty() {
                let mut buffer = vec![0u8; 4096];
                let mut read = 0u32;
                assert_ne!(
                    unsafe {
                        ReadFile(
                            handle,
                            buffer.as_mut_ptr(),
                            buffer.len() as u32,
                            &mut read,
                            std::ptr::null_mut(),
                        )
                    },
                    0
                );
                ready = replies.feed(&buffer[..read as usize]).unwrap();
            }
            assert_eq!(ready[0]["type"].as_str(), Some("readyToExit"));
            unsafe {
                CloseHandle(handle);
            }
        });

        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let (wake_tx, _wake_rx) = mpsc::channel::<()>();
        let waker: Waker = Arc::new(move || {
            let _ = wake_tx.send(());
        });
        start(name, command_rx, event_tx, waker);

        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            BackendEvent::Connected
        );
        command_tx
            .send(BackendCommand::StartInstall {
                location: r"C:\Apps\Example".to_owned(),
                start_menu: true,
                desktop_shortcut: false,
            })
            .unwrap();

        let progress = event_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(progress, BackendEvent::Progress(_)));
        let finished = event_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            finished,
            BackendEvent::InstallFinished {
                success: true,
                error: String::new(),
                operation: None,
            }
        );
        command_tx.send(BackendCommand::ReadyToExit).unwrap();
        assert_eq!(
            event_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            BackendEvent::ReadyToExitSent
        );
        server.join().unwrap();
    }
    #[test]
    fn decode_rejects_bad_finished_message() {
        let message: aip::Message = toml::from_str(
            r#"type = "installFinished"
success = "yes"
"#,
        )
        .unwrap();
        assert!(decode(&message).is_err());
    }

    #[test]
    fn decode_ignores_unknown_and_malformed_progress() {
        let unknown: aip::Message = toml::from_str(r#"type = "futureMessage""#).unwrap();
        assert_eq!(decode(&unknown), Ok(Incoming::Ignore));
        let progress: aip::Message = toml::from_str(
            r#"type = "installProgress"
stage = "extracting"
percent = 101
"#,
        )
        .unwrap();
        assert_eq!(decode(&progress), Ok(Incoming::Ignore));
    }

    #[test]
    fn decode_install_state_and_upgrade_completion() {
        let state: aip::Message = toml::from_str(
            r#"type = "installState"
valid = true
installed = true
operation = "upgrade"
allowed = true
currentVersion = "1.0.0"
version = "1.1.0"
"#,
        )
        .unwrap();
        assert!(matches!(decode(&state), Ok(Incoming::State(_))));

        let finished: aip::Message = toml::from_str(
            r#"type = "installFinished"
success = true
operation = "upgrade"
"#,
        )
        .unwrap();
        assert_eq!(
            decode(&finished),
            Ok(Incoming::Finished(InstallFinished {
                success: true,
                error: String::new(),
                operation: Some(InstallOperation::Upgrade),
            }))
        );
    }

    #[test]
    fn decode_progress_and_completion() {
        let progress: aip::Message = toml::from_str(
            r#"type = "installProgress"
stage = "extracting"
percent = 37
current = 370
total = 1000
"#,
        )
        .unwrap();
        assert_eq!(
            decode(&progress),
            Ok(Incoming::Progress(InstallProgress {
                percent: 37,
                stage: "extracting".to_owned(),
                current: Some(370),
                total: Some(1000),
            }))
        );

        let finished: aip::Message = toml::from_str(
            r#"type = "installFinished"
success = false
"#,
        )
        .unwrap();
        assert_eq!(
            decode(&finished),
            Ok(Incoming::Finished(InstallFinished {
                success: false,
                error: "installation failed".to_owned(),
                operation: None,
            }))
        );
    }
}
