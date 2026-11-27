from __future__ import annotations

from pathlib import Path

import pytest

from voidclient.folders import list_directories


def test_lists_only_directories_in_case_insensitive_order(tmp_path: Path) -> None:
    (tmp_path / "beta").mkdir()
    (tmp_path / "Alpha").mkdir()
    (tmp_path / "file.txt").write_text("not a directory", encoding="utf-8")

    listing = list_directories(str(tmp_path))

    assert listing["path"] == str(tmp_path)
    assert [entry["name"] for entry in listing["entries"]] == ["Alpha", "beta"]
    assert listing["error"] == ""


def test_missing_path_falls_back_to_existing_parent(tmp_path: Path) -> None:
    child = tmp_path / "missing" / "nested"

    listing = list_directories(str(child))

    assert listing["path"] == str(tmp_path)
    assert listing["parent"] == str(tmp_path.parent)


def test_expands_environment_variables(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("VOIDCLIENT_TEST_DIR", str(tmp_path))

    listing = list_directories("%VOIDCLIENT_TEST_DIR%\\child")

    assert listing["path"] == str(tmp_path)
