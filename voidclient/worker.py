from __future__ import annotations

import queue
import threading
from typing import Any

from PySide6.QtCore import QThread, Signal

from . import aip
from .transport import PipeClosedError, PipeError, WinPipe


class BackendWorker(QThread):
    connected = Signal()
    connectionFailed = Signal(str)
    fatalError = Signal(str)
    progress = Signal(int, str, int, int)
    installCompleted = Signal(bool, str)
    sent = Signal(str)
    sendFailed = Signal(str, str)

    def __init__(self, pipe_name: str) -> None:
        super().__init__()
        self._pipe_name = pipe_name
        self._outbox: queue.Queue[tuple[bytes, str | None]] = queue.Queue()
        self._stop = threading.Event()
        self._pipe: WinPipe | None = None
        self._install_finished = False

    def run(self) -> None:
        try:
            pipe = WinPipe.connect(self._pipe_name, stop_event=self._stop)
        except (PipeError, aip.AipError) as error:
            self.connectionFailed.emit(str(error))
            return
        self._pipe = pipe
        self.connected.emit()
        frames = aip.FrameBuffer()
        while not self._stop.is_set():
            self._drain_outbox()
            try:
                if pipe.peek_available():
                    for message in frames.feed(pipe.read_available()):
                        self._dispatch(message)
                else:
                    self._stop.wait(0.02)
            except PipeClosedError:
                if not self._install_finished:
                    self.fatalError.emit("the installer service disconnected unexpectedly")
                break
            except (PipeError, aip.AipError) as error:
                if not self._install_finished:
                    self.fatalError.emit(str(error))
                break
        pipe.close()
        self._pipe = None

    def stop(self) -> None:
        self._stop.set()

    def enqueue_install(self, location: str, start_menu: bool, desktop: bool) -> None:
        payload = aip.encode_messages(aip.settings_messages(location, start_menu, desktop))
        self._outbox.put((payload, None))

    def enqueue_ready_to_exit(self) -> None:
        self._outbox.put((aip.serialize_message(aip.READY_TO_EXIT_MESSAGE), "readyToExit"))

    def _drain_outbox(self) -> None:
        if self._pipe is None:
            return
        while True:
            try:
                payload, request_id = self._outbox.get_nowait()
            except queue.Empty:
                return
            try:
                self._pipe.write_all(payload)
            except (PipeError, PipeClosedError) as error:
                if request_id:
                    self.sendFailed.emit(request_id, str(error))
                else:
                    self.fatalError.emit(str(error))
                self._stop.set()
                return
            if request_id:
                self.sent.emit(request_id)

    def _dispatch(self, message: dict[str, Any]) -> None:
        message_type = message.get("type")
        if message_type == "installProgress":
            parsed = aip.parse_progress(message)
            if parsed is not None:
                self.progress.emit(
                    parsed.percent,
                    parsed.stage,
                    -1 if parsed.current is None else parsed.current,
                    -1 if parsed.total is None else parsed.total,
                )
            return
        if message_type == "installFinished":
            success = message.get("success")
            if type(success) is not bool:
                self.fatalError.emit("backend sent an invalid installFinished message")
                self._stop.set()
                return
            error = message.get("error")
            if not isinstance(error, str):
                error = ""
            if not success and not error:
                error = "installation failed"
            self._install_finished = True
            self.installCompleted.emit(success, error)
