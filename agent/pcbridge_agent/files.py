# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Comparing a job's folder with the Mac's before the job starts.

The Mac asks what is here (:func:`list_folder`), settles same-size files whose times differ by their
contents (:func:`different`), and has files the user deleted on the Mac taken away here too
(:func:`remove`), so a job never sees an old version of a file or a file that is gone.
"""

from __future__ import annotations

import os
import time
from collections.abc import Collection, Iterable
from pathlib import Path

from .cache import hash_file

LIST_MAX_FILES = 100_000
# Same time, allowing for how it was rounded on its way here (milliseconds).
SAME_TIME_S = 0.01


def list_folder(folder: Path, skip: Collection[str], limit: int = LIST_MAX_FILES) -> dict:
    """Every file below ``folder``: ``[path inside it, size, modified time]``.

    ``skip``: folder names left out (the Mac sends its own list, so both sides look at the same files).
    """
    files: list[tuple[str, int, float]] = []
    complete = True
    todo = [(str(folder), "")]
    while todo and complete:
        path, prefix = todo.pop()
        try:
            entries = os.scandir(path)
        except OSError:
            continue
        with entries:
            for e in entries:
                try:
                    if e.is_dir(follow_symlinks=False):
                        if e.name not in skip:
                            todo.append((e.path, f"{prefix}{e.name}/"))
                    elif e.is_file(follow_symlinks=False) and not e.name.endswith(".pcbridge-part"):
                        st = e.stat()
                        files.append((prefix + e.name, st.st_size, st.st_mtime))
                except OSError:
                    continue
                if len(files) >= limit:
                    complete = False
                    break
    # The time here: the two computers' clocks can be some seconds apart.
    return {"files": files, "complete": complete, "now": time.time()}


def different(files: Iterable[tuple[Path, str, float, str]]) -> list[str]:
    """Which files don't have the Mac's contents: ``(path, sha256, the Mac's time, name to report)``.

    The ones that do get the Mac's time, so they needn't be read again before the next job.
    """
    out = []
    for path, sha256, mtime, name in files:
        try:
            if hash_file(path) == sha256:
                os.utime(path, (mtime, mtime))
            else:
                out.append(name)
        except OSError:
            out.append(name)
    return out


def remove(workspace: Path, files: Iterable[tuple[Path, int, float]]) -> list[Path]:
    """Take away files the user deleted on the Mac; returns the ones removed.

    Only a file that is still exactly the one the Mac asked about. Like files deleted by the folder
    copy, they go to the shared folder's ``.stversions`` bin for 14 days.
    """
    removed = []
    for path, size, mtime in files:
        try:
            shared, *inside = path.relative_to(workspace).parts
            st = path.stat()
            if not inside or st.st_size != size or abs(st.st_mtime - mtime) > SAME_TIME_S:
                continue
            kept = workspace.joinpath(shared, ".stversions", *inside)
            kept.parent.mkdir(parents=True, exist_ok=True)
            os.replace(path, kept)
            os.utime(kept)  # its 14 days start now
            removed.append(path)
        except (OSError, ValueError):
            continue
    return removed


def by_shared_folder(workspace: Path, files: Iterable[Path], most: int = 40) -> dict[str, list[str]]:
    """Shared folder name -> the places inside it that hold these files, for asking Syncthing to look.

    A file at the top of a shared folder is named itself: its folder would be everything.
    """
    out: dict[str, set[str]] = {}
    for f in files:
        try:
            shared, *inside = f.relative_to(workspace).parts
        except ValueError:
            continue
        if inside:
            out.setdefault(shared, set()).add("/".join(inside[:-1] or inside))
    return {name: sorted(places)[:most] for name, places in out.items()}
