"""Compatibility shim for RinUI on a Qt Quick-only deployment."""

from __future__ import annotations

import sys
import types

from PySide6.QtGui import QGuiApplication

# RinUI 0.5.0 imports QApplication but only calls APIs available on
# QGuiApplication. Supplying the shim lets the frozen client omit Qt Widgets.
_qt_widgets = types.ModuleType("PySide6.QtWidgets")
_qt_widgets.QApplication = QGuiApplication
sys.modules.setdefault("PySide6.QtWidgets", _qt_widgets)
