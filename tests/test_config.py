from __future__ import annotations

from pathlib import Path

import pytest

from voidclient.config import ConfigError, read_config


def write_config(root: Path, text: str) -> None:
    (root / "config.toml").write_text(text, encoding="utf-8")


def test_reads_config_and_resolves_resources(tmp_path: Path) -> None:
    (tmp_path / "assets").mkdir()
    (tmp_path / "assets" / "icon.ico").write_bytes(b"icon")
    (tmp_path / "assets" / "background.png").write_bytes(b"image")
    write_config(
        tmp_path,
        r"""
protocol = 1
name = "Example App"
icon = "assets/icon.ico"
background = "assets/background.png"

[defaults]
installLocation = '%LocalAppData%\Programs\Example App'
createStartMenuFolder = true
createDesktopShortcut = false
""",
    )
    config = read_config(tmp_path)
    assert config.name == "Example App"
    assert config.icon_path is not None
    assert config.background.kind == "image"
    assert "Example App" in config.defaults.install_location
    assert config.defaults.create_start_menu_folder is True
    assert config.defaults.create_desktop_shortcut is False


def test_color_effect_and_unknown_resource_fallback(tmp_path: Path) -> None:
    write_config(
        tmp_path,
        r"""
protocol = 1
name = "Example"
icon = "../outside.ico"
background = "acrylic"

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
""",
    )
    config = read_config(tmp_path)
    assert config.icon_path is None
    assert config.background.kind == "effect"
    assert config.background.value == "acrylic"


def test_rejects_boolean_protocol(tmp_path: Path) -> None:
    write_config(
        tmp_path,
        r"""
protocol = true
name = "Example"
[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
""",
    )
    with pytest.raises(ConfigError):
        read_config(tmp_path)


def test_rejects_invalid_config(tmp_path: Path) -> None:
    write_config(
        tmp_path,
        r"""
protocol = true
name = ""
[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
""",
    )
    with pytest.raises(ConfigError):
        read_config(tmp_path)
