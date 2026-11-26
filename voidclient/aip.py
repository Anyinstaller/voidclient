from __future__ import annotations

import json
import re
import tomllib
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from typing import Any

MAX_FRAME_SIZE = 1024 * 1024
CONNECT_TIMEOUT_SECONDS = 30.0
PIPE_ARGUMENT = "--aip-pipe-name"
_PIPE_RE = re.compile(r"^aip-[0-9a-fA-F]{32,128}-client$")


class AipError(Exception):
    """A fatal AIP framing or message error."""


@dataclass(frozen=True)
class InstallProgress:
    percent: int
    stage: str
    current: int | None = None
    total: int | None = None


def parse_pipe_argument(arguments: Sequence[str]) -> str:
    pipe_name: str | None = None
    index = 1
    while index < len(arguments):
        argument = arguments[index]
        if argument == PIPE_ARGUMENT:
            if pipe_name is not None:
                raise AipError(f"{PIPE_ARGUMENT} may only be specified once")
            index += 1
            if index >= len(arguments):
                raise AipError("--aip-pipe-name requires a value")
            pipe_name = arguments[index]
        elif argument.startswith(f"{PIPE_ARGUMENT}="):
            if pipe_name is not None:
                raise AipError(f"{PIPE_ARGUMENT} may only be specified once")
            pipe_name = argument.split("=", 1)[1]
        index += 1

    if pipe_name is None:
        raise AipError("missing required --aip-pipe-name argument")
    validate_pipe_name(pipe_name)
    return pipe_name


def validate_pipe_name(name: str) -> None:
    if not _PIPE_RE.fullmatch(name):
        raise AipError("pipe name must match aip-<32-to-128-hex>-client")


def pipe_path(name: str) -> str:
    validate_pipe_name(name)
    return rf"\\.\pipe\{name}"


def encode_frame(body: bytes) -> bytes:
    if not 1 <= len(body) <= MAX_FRAME_SIZE:
        raise AipError(f"invalid frame body length: {len(body)}")
    if body.endswith(b"\0"):
        raise AipError("frame body must not end with NUL")
    return len(body).to_bytes(4, "little") + body


def parse_message(body: bytes) -> dict[str, Any]:
    if not 1 <= len(body) <= MAX_FRAME_SIZE:
        raise AipError(f"invalid frame body length: {len(body)}")
    if body.startswith(b"\xef\xbb\xbf"):
        raise AipError("frame body must not start with a BOM")
    if body.endswith(b"\0"):
        raise AipError("frame body must not end with NUL")
    try:
        text = body.decode("utf-8")
    except UnicodeDecodeError as error:
        raise AipError("frame body is not valid UTF-8") from error
    try:
        document = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise AipError("frame body is not valid TOML") from error
    if not isinstance(document, dict):
        raise AipError("frame root must be a TOML table")
    if not isinstance(document.get("type"), str) or not document["type"]:
        raise AipError("frame is missing a non-empty string 'type' field")
    return document


class FrameBuffer:
    def __init__(self) -> None:
        self._buffer = bytearray()

    def feed(self, data: bytes) -> list[dict[str, Any]]:
        if data:
            self._buffer.extend(data)
        messages: list[dict[str, Any]] = []
        while len(self._buffer) >= 4:
            length = int.from_bytes(self._buffer[:4], "little")
            if not 1 <= length <= MAX_FRAME_SIZE:
                raise AipError(f"invalid frame length: {length}")
            if len(self._buffer) < 4 + length:
                break
            body = bytes(self._buffer[4 : 4 + length])
            del self._buffer[: 4 + length]
            messages.append(parse_message(body))
        return messages


def parse_progress(document: dict[str, Any]) -> InstallProgress | None:
    percent = document.get("percent")
    stage = document.get("stage")
    if type(percent) is not int or not 0 <= percent <= 100:
        return None
    if not isinstance(stage, str) or not stage:
        return None

    current = document.get("current")
    total = document.get("total")
    if current is not None and (type(current) is not int or current < 0):
        return None
    if total is not None and (type(total) is not int or total < 0):
        return None
    if current is not None and total is not None and current > total:
        return None
    return InstallProgress(percent=percent, stage=stage, current=current, total=total)


def _toml_string(value: str) -> str:
    return json.dumps(value, ensure_ascii=False)


def serialize_message(document: dict[str, Any]) -> bytes:
    message_type = document.get("type")
    if not isinstance(message_type, str) or not message_type:
        raise AipError("message is missing a string type")
    lines = [f"type = {_toml_string(message_type)}"]
    for key, value in document.items():
        if key == "type":
            continue
        if isinstance(value, bool):
            lines.append(f"{key} = {'true' if value else 'false'}")
        elif isinstance(value, str):
            lines.append(f"{key} = {_toml_string(value)}")
        elif type(value) is int:
            lines.append(f"{key} = {value}")
        else:
            raise AipError(f"unsupported TOML value for {key!r}")
    return encode_frame(("\n".join(lines) + "\n").encode("utf-8"))


def encode_messages(messages: Iterable[dict[str, Any]]) -> bytes:
    return b"".join(serialize_message(message) for message in messages)


def settings_messages(location: str, start_menu: bool, desktop: bool) -> list[dict[str, Any]]:
    return [
        {"type": "setInstallLocation", "value": location},
        {"type": "setCreateStartMenuFolder", "value": start_menu},
        {"type": "setCreateDesktopShortcut", "value": desktop},
        {"type": "startInstall"},
    ]


READY_TO_EXIT_MESSAGE = {"type": "readyToExit"}
