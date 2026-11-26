from __future__ import annotations

import os
import re
import tomllib
from dataclasses import dataclass
from pathlib import Path

PROTOCOL_VERSION = 1
MAX_CONFIG_BYTES = 64 * 1024
MAX_RESOURCE_BYTES = 64 * 1024 * 1024
_FILE_ATTRIBUTE_REPARSE_POINT = 0x400
_INVALID_COMPONENT_CHARS = re.compile(r'[<>:"|?*\x00-\x1f]')
_ENV_RE = re.compile(r"%([^%]+)%")
_DEVICE_RE = re.compile(r"^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9]|LPT[1-9])(?:\.|$)", re.I)


class ConfigError(Exception):
    pass


@dataclass(frozen=True)
class Defaults:
    install_location: str
    create_start_menu_folder: bool
    create_desktop_shortcut: bool


@dataclass(frozen=True)
class Background:
    kind: str
    value: str | None = None


@dataclass(frozen=True)
class ClientConfig:
    name: str
    icon_path: Path | None
    background: Background
    defaults: Defaults


def read_config(package_root: Path) -> ClientConfig:
    package_root = package_root.resolve()
    config_path = package_root / "config.toml"
    _require_plain_file(config_path, "config.toml", MAX_CONFIG_BYTES)
    try:
        raw = config_path.read_bytes()
    except OSError as error:
        raise ConfigError(f"cannot read config.toml: {error}") from error
    if raw.startswith(b"\xef\xbb\xbf"):
        raise ConfigError("config.toml must not start with a BOM")
    try:
        document = tomllib.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
        raise ConfigError("config.toml is not valid UTF-8 TOML") from error

    if type(document.get("protocol")) is not int or document.get("protocol") != PROTOCOL_VERSION:
        raise ConfigError("unsupported AIP protocol")
    name = document.get("name")
    if not isinstance(name, str) or not 1 <= len(name) <= 128:
        raise ConfigError("name must be a string of 1 to 128 characters")
    if any(ord(character) < 0x20 or ord(character) == 0x7F for character in name):
        raise ConfigError("name must not contain control characters")

    defaults_table = document.get("defaults")
    if not isinstance(defaults_table, dict):
        raise ConfigError("defaults must be a table")
    location = defaults_table.get("installLocation")
    if not isinstance(location, str) or not location:
        raise ConfigError("defaults.installLocation must be a non-empty string")
    start_menu = defaults_table.get("createStartMenuFolder")
    desktop = defaults_table.get("createDesktopShortcut")
    if type(start_menu) is not bool or type(desktop) is not bool:
        raise ConfigError("shortcut defaults must be booleans")

    icon_path = _resolve_image(package_root, document.get("icon"), "icon")
    background = _resolve_background(package_root, document.get("background"))
    return ClientConfig(
        name=name,
        icon_path=icon_path,
        background=background,
        defaults=Defaults(
            install_location=_expand_environment(location),
            create_start_menu_folder=start_menu,
            create_desktop_shortcut=desktop,
        ),
    )


def _expand_environment(value: str) -> str:
    def replace(match: re.Match[str]) -> str:
        name = match.group(1)
        expanded = os.environ.get(name)
        if expanded is None:
            raise ConfigError(f"environment variable %{name}% is not defined")
        return expanded

    return _ENV_RE.sub(replace, value)


def _resolve_background(package_root: Path, value: object) -> Background:
    if value is None or value == "":
        return Background("color", "#FFFFFF")
    if not isinstance(value, str):
        raise ConfigError("background must be a string")
    lowered = value.lower()
    effects = {
        "acrylic": "acrylic",
        "acrylicblur": "acrylic",
        "mica": "mica",
        "windowsmanaged": "mica",
        "transparent": "none",
    }
    if lowered in effects:
        return Background("effect", effects[lowered])
    if re.fullmatch(r"#[0-9a-fA-F]{6}", value):
        return Background("color", value)
    path = _resolve_image(package_root, value, "background", required=False)
    return Background("image", str(path)) if path is not None else Background("color", "#FFFFFF")


def _resolve_image(
    package_root: Path,
    value: object,
    field: str,
    *,
    required: bool = False,
) -> Path | None:
    if value is None or value == "":
        return None
    if not isinstance(value, str):
        raise ConfigError(f"{field} must be a string")
    try:
        relative = _validate_relative_path(value)
        candidate = package_root.joinpath(*relative.split("/"))
        _require_plain_file(candidate, field, MAX_RESOURCE_BYTES)
        candidate = candidate.resolve()
        if package_root not in candidate.parents and candidate != package_root:
            raise ConfigError(f"{field} escapes the package root")
        return candidate
    except ConfigError:
        if required:
            raise
        return None


def _validate_relative_path(value: str) -> str:
    normalized = value.replace("\\", "/")
    if normalized.startswith("/") or ":" in normalized:
        raise ConfigError("resource path must be package-relative")
    components = normalized.split("/")
    if not components or any(not component for component in components):
        raise ConfigError("resource path contains an empty component")
    for component in components:
        if component in {".", ".."}:
            raise ConfigError("resource path contains a relative component")
        if component.endswith((".", " ")):
            raise ConfigError("resource component ends with a dot or space")
        if _INVALID_COMPONENT_CHARS.search(component) or _DEVICE_RE.match(component):
            raise ConfigError(f"invalid resource component: {component!r}")
    return normalized


def _require_plain_file(path: Path, label: str, max_size: int) -> None:
    try:
        stat = path.lstat()
    except OSError as error:
        raise ConfigError(f"cannot inspect {label}: {error}") from error
    if getattr(stat, "st_file_attributes", 0) & _FILE_ATTRIBUTE_REPARSE_POINT:
        raise ConfigError(f"{label} must not be a reparse point")
    if not path.is_file():
        raise ConfigError(f"{label} is not a regular file")
    if stat.st_size > max_size:
        raise ConfigError(f"{label} is too large")
    for ancestor in path.parents:
        try:
            ancestor_stat = ancestor.lstat()
        except OSError:
            continue
        if getattr(ancestor_stat, "st_file_attributes", 0) & _FILE_ATTRIBUTE_REPARSE_POINT:
            raise ConfigError(f"{label} has a reparse-point ancestor")
