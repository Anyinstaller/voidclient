from __future__ import annotations

import pytest

from voidclient import aip


def test_frame_roundtrip_and_buffer_split() -> None:
    body = b'type = "installFinished"\nsuccess = true\n'
    frame = aip.encode_frame(body)
    buffer = aip.FrameBuffer()
    assert buffer.feed(frame[:2]) == []
    messages = buffer.feed(frame[2:])
    assert messages == [{"type": "installFinished", "success": True}]


def test_serialize_messages_and_parse_progress() -> None:
    data = aip.encode_messages(aip.settings_messages(r"C:\Apps\Example", True, False))
    messages = aip.FrameBuffer().feed(data)
    assert [message["type"] for message in messages] == [
        "setInstallLocation",
        "setCreateStartMenuFolder",
        "setCreateDesktopShortcut",
        "startInstall",
    ]
    assert messages[0]["value"] == r"C:\Apps\Example"
    assert messages[1]["value"] is True
    assert messages[2]["value"] is False


def test_progress_validation() -> None:
    progress = aip.parse_progress(
        {
            "type": "installProgress",
            "stage": "extracting",
            "percent": 40,
            "current": 400,
            "total": 1000,
        }
    )
    assert progress == aip.InstallProgress(40, "extracting", 400, 1000)
    assert aip.parse_progress({"stage": "extracting", "percent": 101}) is None
    assert aip.parse_progress({"stage": "extracting", "percent": True}) is None
    assert aip.parse_progress({"stage": "", "percent": 50}) is None
    assert (
        aip.parse_progress(
            {
                "stage": "extracting",
                "percent": 50,
                "current": 100,
                "total": 50,
            }
        )
        is None
    )


def test_pipe_argument_is_strict_but_ignores_unknown_arguments() -> None:
    name = "aip-0123456789abcdef0123456789abcdef-client"
    assert (
        aip.parse_pipe_argument(["client.exe", "--ignored", "x", "--aip-pipe-name", name]) == name
    )
    with pytest.raises(aip.AipError):
        aip.parse_pipe_argument(["client.exe", "aip-short-client"])
    with pytest.raises(aip.AipError):
        aip.validate_pipe_name("aip-0123456789abcdef0123456789abcdef-backend")


def test_invalid_frames_are_rejected() -> None:
    with pytest.raises(aip.AipError):
        aip.parse_message(b"")
    with pytest.raises(aip.AipError):
        aip.parse_message(b'\xef\xbb\xbftype = "x"')
    with pytest.raises(aip.AipError):
        aip.parse_message(b"type = 1")
    with pytest.raises(aip.AipError):
        aip.FrameBuffer().feed((0).to_bytes(4, "little") + b"x")
    with pytest.raises(aip.AipError):
        aip.FrameBuffer().feed((aip.MAX_FRAME_SIZE + 1).to_bytes(4, "little"))
