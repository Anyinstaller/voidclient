from pathlib import Path

from PySide6.QtCore import QSize

from voidclient.icon_provider import AppIconProvider, _read_image


def test_largest_ico_frame_is_selected() -> None:
    image = _read_image(Path(__file__).resolve().parents[1] / "band.ico")

    assert not image.isNull()
    assert (image.width(), image.height()) == (256, 256)


def test_missing_icon_has_no_preview() -> None:
    provider = AppIconProvider(None)
    size = QSize()

    image = provider.requestImage("current", size, QSize(256, 256))

    assert not provider.has_image
    assert image.isNull()
    assert size.isEmpty()
