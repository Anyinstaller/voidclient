from __future__ import annotations

import os
import string
from pathlib import Path
from typing import Any


def _existing_directory(value: str) -> Path:
    expanded = os.path.expandvars(os.path.expanduser(value.strip()))
    if not expanded:
        return Path.home()
    candidate = Path(expanded)
    if not candidate.is_absolute():
        candidate = Path.home() / candidate
    for path in (candidate, *candidate.parents):
        try:
            if path.is_dir():
                return path
        except OSError:
            continue
    return Path.home()


def _drive_entries() -> list[dict[str, str]]:
    entries = []
    for letter in string.ascii_uppercase:
        root = f"{letter}:\\"
        if os.path.exists(root):
            entries.append({"name": root, "path": root})
    return entries


def list_directories(current: str) -> dict[str, Any]:
    if not current.strip():
        return {"path": "", "parent": "", "entries": _drive_entries(), "error": ""}

    directory = _existing_directory(current)
    error = ""
    entries: list[dict[str, str]] = []
    try:
        with os.scandir(directory) as iterator:
            for entry in iterator:
                try:
                    if entry.is_dir():
                        entries.append({"name": entry.name, "path": entry.path})
                except OSError:
                    continue
    except OSError as exc:
        error = str(exc)
    entries.sort(key=lambda entry: entry["name"].casefold())
    parent = directory.parent
    return {
        "path": str(directory),
        "parent": "" if parent == directory else str(parent),
        "entries": entries,
        "error": error,
    }
