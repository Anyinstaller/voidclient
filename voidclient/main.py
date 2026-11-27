from __future__ import annotations

import contextlib
import os
import sys
import traceback
from pathlib import Path

from PySide6.QtCore import QLocale, Qt
from PySide6.QtGui import QGuiApplication
from PySide6.QtWidgets import QApplication, QMessageBox
from RinUI import RinUIWindow

from .aip import AipError, parse_pipe_argument
from .bridge import ClientBridge
from .config import ConfigError, read_config


def _resource_path(relative: str) -> Path:
    candidates = [Path(__file__).resolve().parent / relative]
    if getattr(sys, "frozen", False):
        bundle_root = Path(sys._MEIPASS)
        candidates.extend(
            [
                bundle_root / "voidclient" / relative,
                bundle_root / "assets" / "voidclient" / relative,
                Path(sys.executable).resolve().parent / "assets" / "voidclient" / relative,
            ]
        )
    for candidate in candidates:
        if candidate.exists():
            return candidate
    raise FileNotFoundError(
        "cannot locate bundled resource; tried: " + "; ".join(str(path) for path in candidates)
    )


def _default_language() -> str:
    return "zh_CN" if QLocale.system().name().lower().startswith("zh") else "en_US"


def main(argv: list[str] | None = None) -> int:
    os.environ.setdefault("QML_DISABLE_DISK_CACHE", "1")
    os.environ.setdefault("QT_QUICK_CONTROLS_STYLE", "Basic")
    arguments = list(sys.argv if argv is None else argv)
    QGuiApplication.setHighDpiScaleFactorRoundingPolicy(
        Qt.HighDpiScaleFactorRoundingPolicy.PassThrough
    )
    app = QApplication(arguments)
    app.setOrganizationName("Anyinstaller")
    app.setApplicationName("Anyinstaller")

    try:
        pipe_name = parse_pipe_argument(arguments)
        config = read_config(Path.cwd())
    except (AipError, ConfigError) as error:
        traceback.print_exc()
        QMessageBox.critical(None, "Anyinstaller", str(error))
        return 1

    try:
        window = RinUIWindow()
        bridge = ClientBridge(config, pipe_name, window, _default_language())
        window.engine.rootContext().setContextProperty("Backend", bridge)
        window.load(_resource_path("qml/Main.qml"))
        if config.icon_path is not None:
            with contextlib.suppress(Exception):
                window.setIcon(config.icon_path)
    except Exception as error:
        traceback.print_exc()
        QMessageBox.critical(None, "Anyinstaller", str(error))
        return 1

    bridge.quitRequested.connect(app.quit)
    app.aboutToQuit.connect(bridge.shutdown)
    result = app.exec()
    bridge.shutdown()
    return result
