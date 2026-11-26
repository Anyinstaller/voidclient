from __future__ import annotations

import contextlib

from PySide6.QtCore import Property, QLocale, QObject, QTimer, QUrl, Signal, Slot
from PySide6.QtWidgets import QApplication, QFileDialog
from RinUI import RinUITranslator

from .config import ClientConfig
from .worker import BackendWorker

_TEXTS = {
    "zh_CN": {"choose_folder": "选择安装文件夹"},
    "en_US": {"choose_folder": "Choose installation folder"},
}


def _theme_mode_for_background(kind: str, color: str) -> str:
    if kind != "color":
        return ""
    try:
        red = int(color[1:3], 16) / 255.0
        green = int(color[3:5], 16) / 255.0
        blue = int(color[5:7], 16) / 255.0
    except (ValueError, IndexError):
        return "Light"
    luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue
    return "Light" if luminance >= 0.5 else "Dark"


class ClientBridge(QObject):
    languageChanged = Signal()
    connectionChanged = Signal()
    progressChanged = Signal()
    canExitChanged = Signal()
    fatalError = Signal(str)
    installCompleted = Signal(bool, str)
    quitRequested = Signal()

    def __init__(
        self,
        config: ClientConfig,
        pipe_name: str,
        window: object,
        default_language: str,
    ) -> None:
        super().__init__()
        self._config = config
        self._window = window
        self._language = default_language if default_language in _TEXTS else "en_US"
        self._connected = False
        self._can_exit = False
        self._has_fatal_error = False
        self._fatal_message = ""
        self._install_finished = False
        self._exit_requested = False
        self._shutdown_started = False
        self._progress_percent = -1
        self._progress_stage = "preparing"
        self._translator = None

        self._background_url = (
            QUrl.fromLocalFile(config.background.value).toString()
            if config.background.kind == "image" and config.background.value
            else ""
        )
        self._background_color = (
            config.background.value
            if config.background.kind == "color" and config.background.value
            else ("#00000000" if config.background.kind == "effect" else "#FFFFFF")
        )
        self._backdrop_effect = (
            config.background.value if config.background.kind == "effect" else ""
        )
        self._theme_mode = _theme_mode_for_background(
            config.background.kind, self._background_color
        )

        if self._theme_mode in {"Light", "Dark"}:
            theme_manager = getattr(window, "theme_manager", None)
            if theme_manager is not None:
                theme_manager.current_theme = self._theme_mode

        self._worker = BackendWorker(pipe_name)
        self._worker.connected.connect(self._on_connected)
        self._worker.connectionFailed.connect(self._on_fatal)
        self._worker.fatalError.connect(self._on_fatal)
        self._worker.progress.connect(self._on_progress)
        self._worker.installCompleted.connect(self._on_install_completed)
        self._worker.sent.connect(self._on_sent)
        self._worker.sendFailed.connect(self._on_send_failed)
        self._apply_translator()
        self._worker.start()

    @Property(str, constant=True)
    def appName(self) -> str:
        return self._config.name

    @Property(str, constant=True)
    def iconUrl(self) -> str:
        return (
            QUrl.fromLocalFile(str(self._config.icon_path)).toString()
            if self._config.icon_path
            else ""
        )

    @Property(str, constant=True)
    def backgroundUrl(self) -> str:
        return self._background_url

    @Property(str, constant=True)
    def backgroundColor(self) -> str:
        return self._background_color

    @Property(str, constant=True)
    def backdropEffect(self) -> str:
        return self._backdrop_effect

    @Property(str, constant=True)
    def themeMode(self) -> str:
        return self._theme_mode

    @Property(str, constant=True)
    def initialInstallLocation(self) -> str:
        return self._config.defaults.install_location

    @Property(bool, constant=True)
    def defaultStartMenu(self) -> bool:
        return self._config.defaults.create_start_menu_folder

    @Property(bool, constant=True)
    def defaultDesktopShortcut(self) -> bool:
        return self._config.defaults.create_desktop_shortcut

    @Property(str, notify=languageChanged)
    def language(self) -> str:
        return self._language

    @Property(bool, notify=connectionChanged)
    def connected(self) -> bool:
        return self._connected

    @Property(bool, notify=canExitChanged)
    def canExit(self) -> bool:
        return self._can_exit

    @Property(bool, notify=canExitChanged)
    def hasFatalError(self) -> bool:
        return self._has_fatal_error

    @Property(str, notify=canExitChanged)
    def fatalMessage(self) -> str:
        return self._fatal_message

    @Property(int, notify=progressChanged)
    def progressPercent(self) -> int:
        return self._progress_percent

    @Property(str, notify=progressChanged)
    def progressStage(self) -> str:
        return self._progress_stage

    @Slot(str)
    def setLanguage(self, language: str) -> None:
        if language not in _TEXTS or language == self._language:
            return
        self._language = language
        self._apply_translator()
        self.languageChanged.emit()
        engine = getattr(self._window, "engine", None)
        if engine is not None:
            with contextlib.suppress(AttributeError, RuntimeError, TypeError):
                engine.retranslate()

    @Slot(str, result=str)
    def browseInstallLocation(self, current: str) -> str:
        title = _TEXTS.get(self._language, _TEXTS["en_US"])["choose_folder"]
        selected = QFileDialog.getExistingDirectory(None, title, current)
        return selected or ""

    @Slot(str, bool, bool)
    def startInstall(self, location: str, start_menu: bool, desktop: bool) -> None:
        if not self._connected:
            self._set_fatal("the installer service is not connected")
            return
        if not location.strip():
            self._set_fatal("install location must not be empty")
            return
        self._install_finished = False
        self._exit_requested = False
        self._shutdown_started = False
        self._progress_percent = -1
        self._progress_stage = ""
        self.progressChanged.emit()
        self._worker.enqueue_install(location.strip(), bool(start_menu), bool(desktop))

    @Slot()
    def requestExit(self) -> None:
        if not self._can_exit or self._exit_requested:
            return
        self._exit_requested = True
        if not self._connected:
            QTimer.singleShot(0, self.quitRequested.emit)
            return
        self._worker.enqueue_ready_to_exit()

    @Slot()
    def shutdown(self) -> None:
        if self._shutdown_started:
            return
        self._shutdown_started = True
        self._worker.stop()
        if not self._worker.wait(3000):
            self._worker.terminate()
            self._worker.wait(2000)

    def _apply_translator(self) -> None:
        app = QApplication.instance()
        if app is None:
            return
        if self._translator is not None:
            app.removeTranslator(self._translator)
        self._translator = RinUITranslator(QLocale(self._language))
        app.installTranslator(self._translator)

    def _on_connected(self) -> None:
        self._connected = True
        self.connectionChanged.emit()

    def _on_progress(self, percent: int, stage: str, _current: int, _total: int) -> None:
        self._progress_percent = max(0, min(100, percent))
        self._progress_stage = stage
        self.progressChanged.emit()

    def _on_install_completed(self, success: bool, error: str) -> None:
        self._install_finished = True
        self._can_exit = True
        self.canExitChanged.emit()
        self.installCompleted.emit(success, error)

    def _on_fatal(self, message: str) -> None:
        if self._install_finished:
            return
        self._set_fatal(message)

    def _set_fatal(self, message: str) -> None:
        self._has_fatal_error = True
        self._fatal_message = message or "installation failed"
        if self._connected:
            self._connected = False
            self.connectionChanged.emit()
        self._can_exit = True
        self.canExitChanged.emit()
        self.fatalError.emit(self._fatal_message)

    def _on_sent(self, request_id: str) -> None:
        if request_id == "readyToExit":
            QTimer.singleShot(100, self.quitRequested.emit)

    def _on_send_failed(self, request_id: str, _error: str) -> None:
        if request_id == "readyToExit":
            QTimer.singleShot(100, self.quitRequested.emit)
