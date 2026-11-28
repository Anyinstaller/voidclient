from __future__ import annotations

from pathlib import Path

from PySide6.QtCore import QSize
from PySide6.QtGui import QIcon, QImage, QImageReader
from PySide6.QtQuick import QQuickImageProvider

APP_ICON_PROVIDER = "aipicon"
APP_ICON_URL = f"image://{APP_ICON_PROVIDER}/current"
_ICON_FALLBACK_SIZE = 256


def _read_image(path: Path) -> QImage:
    reader = QImageReader(str(path))
    frame_count = reader.imageCount()
    best_index = 0
    best_area = -1
    for index in range(max(0, frame_count)):
        if not reader.jumpToImage(index):
            continue
        frame_size = reader.size()
        area = frame_size.width() * frame_size.height()
        if area > best_area:
            best_area = area
            best_index = index
    if frame_count > 0 and reader.jumpToImage(best_index):
        image = reader.read()
        if not image.isNull():
            return image

    pixmap = QIcon(str(path)).pixmap(QSize(_ICON_FALLBACK_SIZE, _ICON_FALLBACK_SIZE))
    return pixmap.toImage()


class AppIconProvider(QQuickImageProvider):
    def __init__(self, icon_path: Path | None) -> None:
        super().__init__(QQuickImageProvider.Image)
        self._image = QImage() if icon_path is None else _read_image(icon_path)

    @property
    def has_image(self) -> bool:
        return not self._image.isNull()

    def requestImage(self, image_id: str, size: QSize, requested_size: QSize) -> QImage:
        del image_id, requested_size
        image = self._image
        if not image.isNull():
            size.setWidth(image.width())
            size.setHeight(image.height())
        return image
