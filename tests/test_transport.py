from __future__ import annotations

import queue
import secrets
import threading
import time

import win32file
import win32pipe

from voidclient import aip
from voidclient.transport import WinPipe


def test_named_pipe_roundtrip() -> None:
    name = f"aip-{secrets.token_hex(16)}-client"
    path = aip.pipe_path(name)
    ready = threading.Event()
    outcome: queue.Queue[Exception | None] = queue.Queue()

    def server() -> None:
        handle = None
        try:
            handle = win32pipe.CreateNamedPipe(
                path,
                win32pipe.PIPE_ACCESS_DUPLEX,
                win32pipe.PIPE_TYPE_BYTE
                | win32pipe.PIPE_READMODE_BYTE
                | win32pipe.PIPE_WAIT
                | win32pipe.PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1024 * 1024,
                1024 * 1024,
                0,
                None,
            )
            ready.set()
            win32pipe.ConnectNamedPipe(handle, None)
            frames = aip.FrameBuffer()
            messages: list[dict] = []
            deadline = time.monotonic() + 5
            while len(messages) < 4 and time.monotonic() < deadline:
                _, data = win32file.ReadFile(handle, 64 * 1024)
                messages.extend(frames.feed(data))
            if [message.get("type") for message in messages] != [
                "setInstallLocation",
                "setCreateStartMenuFolder",
                "setCreateDesktopShortcut",
                "startInstall",
            ]:
                raise AssertionError(f"unexpected client messages: {messages}")
            response = aip.serialize_message(
                {
                    "type": "installProgress",
                    "stage": "extracting",
                    "percent": 42,
                    "current": 42,
                    "total": 100,
                }
            ) + aip.serialize_message({"type": "installFinished", "success": True})
            win32file.WriteFile(handle, response)
        except Exception as error:  # noqa: BLE001
            outcome.put(error)
            ready.set()
        else:
            outcome.put(None)
        finally:
            if handle is not None:
                win32file.CloseHandle(handle)

    thread = threading.Thread(target=server, daemon=True)
    thread.start()
    assert ready.wait(2)
    pipe = WinPipe.connect(name, timeout=2)
    try:
        pipe.write_all(aip.encode_messages(aip.settings_messages(r"C:\Apps\Example", True, False)))
        frames = aip.FrameBuffer()
        messages: list[dict] = []
        deadline = time.monotonic() + 5
        while len(messages) < 2 and time.monotonic() < deadline:
            data = pipe.read_available()
            if data:
                messages.extend(frames.feed(data))
            else:
                time.sleep(0.01)
        assert messages[0]["type"] == "installProgress"
        assert aip.parse_progress(messages[0]) == aip.InstallProgress(42, "extracting", 42, 100)
        assert messages[1] == {"type": "installFinished", "success": True}
    finally:
        pipe.close()
    thread.join(2)
    error = outcome.get_nowait()
    if error is not None:
        raise error
