from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import threading
import time

from .aip import CONNECT_TIMEOUT_SECONDS, pipe_path

GENERIC_READ = 0x80000000
GENERIC_WRITE = 0x40000000
OPEN_EXISTING = 3
FILE_ATTRIBUTE_NORMAL = 0x80
FILE_FLAG_OVERLAPPED = 0x40000000
SECURITY_SQOS_PRESENT = 0x00100000
SECURITY_IDENTIFICATION = 0x00010000
ERROR_IO_PENDING = 997
ERROR_BROKEN_PIPE = 109
ERROR_PIPE_NOT_CONNECTED = 233
ERROR_OPERATION_ABORTED = 995
ERROR_PIPE_BUSY = 231
ERROR_FILE_NOT_FOUND = 2
ERROR_PATH_NOT_FOUND = 3
WAIT_OBJECT_0 = 0
WAIT_TIMEOUT = 0x102
INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value
IO_TIMEOUT_MS = 30_000


class PipeError(Exception):
    pass


class PipeClosedError(PipeError):
    pass


class _Overlapped(ctypes.Structure):
    _fields_ = [
        ("Internal", ctypes.c_size_t),
        ("InternalHigh", ctypes.c_size_t),
        ("Offset", wt.DWORD),
        ("OffsetHigh", wt.DWORD),
        ("hEvent", wt.HANDLE),
    ]


_kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
_kernel32.CreateFileW.argtypes = [
    wt.LPCWSTR,
    wt.DWORD,
    wt.DWORD,
    ctypes.c_void_p,
    wt.DWORD,
    wt.DWORD,
    wt.HANDLE,
]
_kernel32.CreateFileW.restype = wt.HANDLE
_kernel32.CreateEventW.argtypes = [ctypes.c_void_p, wt.BOOL, wt.BOOL, wt.LPCWSTR]
_kernel32.CreateEventW.restype = wt.HANDLE
_kernel32.CloseHandle.argtypes = [wt.HANDLE]
_kernel32.CloseHandle.restype = wt.BOOL
_kernel32.ReadFile.argtypes = [
    wt.HANDLE,
    ctypes.c_void_p,
    wt.DWORD,
    ctypes.POINTER(wt.DWORD),
    ctypes.POINTER(_Overlapped),
]
_kernel32.ReadFile.restype = wt.BOOL
_kernel32.WriteFile.argtypes = [
    wt.HANDLE,
    ctypes.c_void_p,
    wt.DWORD,
    ctypes.POINTER(wt.DWORD),
    ctypes.POINTER(_Overlapped),
]
_kernel32.WriteFile.restype = wt.BOOL
_kernel32.PeekNamedPipe.argtypes = [
    wt.HANDLE,
    ctypes.c_void_p,
    wt.DWORD,
    ctypes.POINTER(wt.DWORD),
    ctypes.POINTER(wt.DWORD),
    ctypes.POINTER(wt.DWORD),
]
_kernel32.PeekNamedPipe.restype = wt.BOOL
_kernel32.GetOverlappedResult.argtypes = [
    wt.HANDLE,
    ctypes.POINTER(_Overlapped),
    ctypes.POINTER(wt.DWORD),
    wt.BOOL,
]
_kernel32.GetOverlappedResult.restype = wt.BOOL
_kernel32.CancelIoEx.argtypes = [wt.HANDLE, ctypes.POINTER(_Overlapped)]
_kernel32.CancelIoEx.restype = wt.BOOL
_kernel32.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
_kernel32.WaitForSingleObject.restype = wt.DWORD


class WinPipe:
    def __init__(self, handle: int) -> None:
        self._handle = handle
        self._closed = False

    @classmethod
    def connect(
        cls,
        name: str,
        timeout: float = CONNECT_TIMEOUT_SECONDS,
        stop_event: threading.Event | None = None,
    ) -> WinPipe:
        full_path = pipe_path(name)
        deadline = time.monotonic() + timeout
        flags = (
            FILE_ATTRIBUTE_NORMAL
            | FILE_FLAG_OVERLAPPED
            | SECURITY_SQOS_PRESENT
            | SECURITY_IDENTIFICATION
        )
        while True:
            if stop_event is not None and stop_event.is_set():
                raise PipeError("named pipe connection cancelled")
            handle = _kernel32.CreateFileW(
                full_path, GENERIC_READ | GENERIC_WRITE, 0, None, OPEN_EXISTING, flags, None
            )
            if handle != INVALID_HANDLE_VALUE:
                return cls(handle)
            error = ctypes.get_last_error()
            if error not in {ERROR_PIPE_BUSY, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND}:
                raise PipeError(f"CreateFileW failed with Windows error {error}")
            if time.monotonic() >= deadline:
                raise PipeError(f"timed out waiting for named pipe {full_path}")
            time.sleep(0.025)

    def close(self) -> None:
        if not self._closed:
            _kernel32.CloseHandle(self._handle)
            self._closed = True

    def __del__(self) -> None:
        self.close()

    def peek_available(self) -> int:
        available = wt.DWORD(0)
        ok = _kernel32.PeekNamedPipe(self._handle, None, 0, None, ctypes.byref(available), None)
        if not ok:
            error = ctypes.get_last_error()
            if error in {ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED}:
                raise PipeClosedError("named pipe closed")
            raise PipeError(f"PeekNamedPipe failed with Windows error {error}")
        return available.value

    def read_available(self, maximum: int = 64 * 1024) -> bytes:
        available = self.peek_available()
        if available == 0:
            return b""
        return self._read(min(available, maximum), IO_TIMEOUT_MS)

    def write_all(self, data: bytes) -> None:
        offset = 0
        while offset < len(data):
            written = self._write(data[offset:], IO_TIMEOUT_MS)
            if written == 0:
                raise PipeError("pipe write made no progress")
            offset += written

    def _read(self, size: int, timeout_ms: int) -> bytes:
        event = _kernel32.CreateEventW(None, True, False, None)
        if not event:
            raise PipeError("CreateEventW failed")
        try:
            buffer = (ctypes.c_ubyte * size)()
            transferred = wt.DWORD(0)
            overlapped = _Overlapped(hEvent=event)
            ok = _kernel32.ReadFile(
                self._handle, buffer, size, ctypes.byref(transferred), ctypes.byref(overlapped)
            )
            if not ok:
                error = ctypes.get_last_error()
                if error in {ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED}:
                    raise PipeClosedError("named pipe closed")
                if error != ERROR_IO_PENDING:
                    raise PipeError(f"ReadFile failed with Windows error {error}")
            transferred = self._wait_result(event, overlapped, timeout_ms)
            return bytes(buffer[: transferred.value])
        finally:
            _kernel32.CloseHandle(event)

    def _write(self, data: bytes, timeout_ms: int) -> int:
        event = _kernel32.CreateEventW(None, True, False, None)
        if not event:
            raise PipeError("CreateEventW failed")
        try:
            buffer = (ctypes.c_ubyte * len(data)).from_buffer_copy(data)
            transferred = wt.DWORD(0)
            overlapped = _Overlapped(hEvent=event)
            ok = _kernel32.WriteFile(
                self._handle, buffer, len(data), ctypes.byref(transferred), ctypes.byref(overlapped)
            )
            if not ok:
                error = ctypes.get_last_error()
                if error in {ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED}:
                    raise PipeClosedError("named pipe closed")
                if error != ERROR_IO_PENDING:
                    raise PipeError(f"WriteFile failed with Windows error {error}")
            transferred = self._wait_result(event, overlapped, timeout_ms)
            return transferred.value
        finally:
            _kernel32.CloseHandle(event)

    def _wait_result(self, event: int, overlapped: _Overlapped, timeout_ms: int) -> wt.DWORD:
        wait = _kernel32.WaitForSingleObject(event, timeout_ms)
        if wait == WAIT_TIMEOUT:
            _kernel32.CancelIoEx(self._handle, ctypes.byref(overlapped))
            remaining = wt.DWORD(0)
            _kernel32.GetOverlappedResult(
                self._handle, ctypes.byref(overlapped), ctypes.byref(remaining), True
            )
            raise PipeError("named pipe I/O timed out")
        if wait != WAIT_OBJECT_0:
            raise PipeError(f"WaitForSingleObject failed: {wait}")
        transferred = wt.DWORD(0)
        if not _kernel32.GetOverlappedResult(
            self._handle, ctypes.byref(overlapped), ctypes.byref(transferred), False
        ):
            error = ctypes.get_last_error()
            if error in {ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED}:
                raise PipeClosedError("named pipe closed")
            if error == ERROR_OPERATION_ABORTED:
                raise PipeError("named pipe operation cancelled")
            raise PipeError(f"GetOverlappedResult failed with Windows error {error}")
        return transferred
