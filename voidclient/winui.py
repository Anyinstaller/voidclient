from __future__ import annotations

import ctypes
from ctypes import wintypes

_MB_OK = 0x00000000
_MB_ICONERROR = 0x00000010

_user32 = ctypes.WinDLL("user32", use_last_error=True)
_user32.MessageBoxW.argtypes = [
    wintypes.HWND,
    wintypes.LPCWSTR,
    wintypes.LPCWSTR,
    wintypes.UINT,
]
_user32.MessageBoxW.restype = ctypes.c_int


def show_error(message: str) -> None:
    _user32.MessageBoxW(None, message[:30000], "Anyinstaller", _MB_OK | _MB_ICONERROR)
