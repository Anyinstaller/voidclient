from __future__ import annotations

import secrets
import threading
import time

import win32file
import win32pipe
from PySide6.QtCore import QCoreApplication, QEventLoop, QTimer

from voidclient import aip
from voidclient.worker import BackendWorker


def test_worker_reports_progress_and_completion() -> None:
    app = QCoreApplication.instance() or QCoreApplication([])
    name = f"aip-{secrets.token_hex(16)}-client"
    path = aip.pipe_path(name)
    server_error: list[Exception] = []
    ready_seen = threading.Event()

    def server() -> None:
        handle = None
        try:
            handle = win32pipe.CreateNamedPipe(
                path,
                win32pipe.PIPE_ACCESS_DUPLEX,
                win32pipe.PIPE_TYPE_BYTE | win32pipe.PIPE_READMODE_BYTE | win32pipe.PIPE_WAIT,
                1,
                1024 * 1024,
                1024 * 1024,
                0,
                None,
            )
            win32pipe.ConnectNamedPipe(handle, None)
            frames = aip.FrameBuffer()
            messages: list[dict] = []
            deadline = time.monotonic() + 5
            while len(messages) < 4 and time.monotonic() < deadline:
                _, data = win32file.ReadFile(handle, 64 * 1024)
                messages.extend(frames.feed(data))
            if len(messages) != 4:
                raise AssertionError(f"expected 4 messages, got {messages}")
            response = aip.serialize_message(
                {
                    "type": "installProgress",
                    "stage": "extracting",
                    "percent": 37,
                    "current": 370,
                    "total": 1000,
                }
            ) + aip.serialize_message({"type": "installFinished", "success": True})
            win32file.WriteFile(handle, response)
            reply_frames = aip.FrameBuffer()
            replies: list[dict] = []
            deadline = time.monotonic() + 5
            while not replies and time.monotonic() < deadline:
                _, data = win32file.ReadFile(handle, 64 * 1024)
                replies.extend(reply_frames.feed(data))
            if not replies or replies[0].get("type") != "readyToExit":
                raise AssertionError(f"expected readyToExit, got {replies}")
            ready_seen.set()
        except Exception as error:  # noqa: BLE001
            server_error.append(error)
        finally:
            if handle is not None:
                win32file.CloseHandle(handle)

    threading.Thread(target=server, daemon=True).start()
    worker = BackendWorker(name)
    progress: list[tuple[int, str]] = []
    completed: list[tuple[bool, str]] = []
    failures: list[str] = []
    loop = QEventLoop()

    worker.connected.connect(lambda: worker.enqueue_install(r"C:\Apps\Example", True, False))
    worker.progress.connect(
        lambda percent, stage, _current, _total: progress.append((percent, stage))
    )

    def on_completed(success: bool, error: str) -> None:
        completed.append((success, error))
        worker.enqueue_ready_to_exit()
        QTimer.singleShot(200, loop.quit)

    worker.installCompleted.connect(on_completed)
    worker.connectionFailed.connect(lambda error: (failures.append(error), loop.quit()))
    worker.fatalError.connect(lambda error: (failures.append(error), loop.quit()))
    worker.start()
    QTimer.singleShot(10_000, loop.quit)
    loop.exec()
    worker.stop()
    worker.wait(3000)

    assert not failures
    assert not server_error
    assert ready_seen.wait(2)
    assert progress == [(37, "extracting")]
    assert completed == [(True, "")]
    app.processEvents()
