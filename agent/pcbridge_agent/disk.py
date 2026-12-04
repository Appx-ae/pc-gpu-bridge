# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Disk space on the PC, and PC Bridge's own files that can be cleaned up.

Only three places under the PCBridge root ever count as PC Bridge's own reclaimable files:

* ``jobs/<day>/<job>``: a finished job's folder (its log, and copies of its outputs). The outputs
  themselves were written to the shared folders, which this module never touches. Outputs written
  only inside the job folder (ComfyUI images) count only once the Mac has fetched them (a
  ``.pulled`` mark, see :func:`mark_pulled`): the helper can't otherwise tell they reached the Mac.
* ``cache/<entry>``: saved results, reused when the same command runs on the same files again.
* ``worker/<dir>``: scratch folders of delegated tasks.

Each must be older than N days and not belong to a job that is still waiting or running. Nothing is
ever followed through a link (a symlink or a Windows junction): a link is removed, never what it
points at, and a path that passes through a link is skipped altogether.
"""

from __future__ import annotations

import json
import os
import shutil
import sys
import time
from collections.abc import Iterable
from dataclasses import dataclass, field
from pathlib import Path

PULLED_MARK = ".pulled"
DEFAULT_OLDER_THAN_DAYS = 7
TERMINAL = {"done", "failed", "cancelled", "interrupted"}


def _is_link(path: str | Path) -> bool:
    p = str(path)
    try:
        return os.path.islink(p) or bool(getattr(os.path, "isjunction", lambda _: False)(p))
    except OSError:
        return True  # can't tell: treat as unsafe


def _inside(root: Path, path: Path) -> bool:
    """``path`` sits under ``root`` with no link anywhere on the way down (and isn't one itself)."""
    try:
        rel = path.relative_to(root)
    except ValueError:
        return False
    cur = root
    for part in rel.parts:
        if part in ("", ".", ".."):
            return False
        cur = cur / part
        if _is_link(cur):
            return False
    return True


def tree_size(path: Path) -> int:
    """Bytes of every file under ``path`` (links are counted as nothing and never followed)."""
    total = 0
    stack = [str(path)]
    while stack:
        try:
            with os.scandir(stack.pop()) as it:
                for e in it:
                    try:
                        if e.is_symlink() or _is_link(e.path):
                            continue
                        if e.is_dir(follow_symlinks=False):
                            stack.append(e.path)
                        elif e.is_file(follow_symlinks=False):
                            total += e.stat(follow_symlinks=False).st_size
                    except OSError:
                        continue
        except OSError:
            continue
    return total


def remove_tree(path: Path) -> None:
    """Delete ``path`` and what's inside it. A link inside is removed itself, never its target."""
    with os.scandir(path) as it:
        entries = list(it)
    for e in entries:
        try:
            if e.is_symlink() or _is_link(e.path):
                try:
                    os.unlink(e.path)
                except OSError:
                    os.rmdir(e.path)  # a directory link or junction on Windows
            elif e.is_dir(follow_symlinks=False):
                remove_tree(Path(e.path))
            else:
                try:
                    os.unlink(e.path)
                except PermissionError:
                    os.chmod(e.path, 0o666)  # read-only files on Windows
                    os.unlink(e.path)
        except FileNotFoundError:
            continue
    os.rmdir(path)


def drive_usage(path: Path) -> dict | None:
    """Free and total bytes of the drive holding ``path`` (None when it can't be read)."""
    try:
        u = shutil.disk_usage(path)
    except OSError:
        return None
    anchor = Path(path).anchor or str(path)
    return {"path": anchor, "free_bytes": u.free, "total_bytes": u.total}


def system_drive() -> Path:
    if sys.platform == "win32":
        return Path(os.environ.get("SystemDrive", "C:") + "\\")
    return Path("/")


def mark_pulled(root: Path, file: Path) -> None:
    """Remember that the Mac fetched a file from a job's folder, so the folder may be cleaned up."""
    try:
        rel = file.relative_to(root / "jobs")
    except ValueError:
        return
    if len(rel.parts) < 3:  # jobs/<day>/<job>/...
        return
    try:
        (root / "jobs" / rel.parts[0] / rel.parts[1] / PULLED_MARK).touch()
    except OSError:
        pass


@dataclass
class Item:
    kind: str  # "job" | "cache" | "worker"
    path: Path
    bytes: int


@dataclass
class Plan:
    older_than_days: int
    items: list[Item] = field(default_factory=list)
    own_bytes: dict[str, int] = field(default_factory=lambda: {"jobs": 0, "cache": 0, "worker": 0})

    def total(self, kind: str | None = None) -> int:
        return sum(i.bytes for i in self.items if kind is None or i.kind == kind)

    def count(self, kind: str) -> int:
        return sum(1 for i in self.items if i.kind == kind)

    def summary(self) -> dict:
        own = dict(self.own_bytes)
        return {
            "own_bytes": sum(own.values()),
            "jobs_bytes": own["jobs"],
            "cache_bytes": own["cache"],
            "worker_bytes": own["worker"],
            "reclaim": {
                "older_than_days": self.older_than_days,
                "jobs_count": self.count("job"),
                "jobs_bytes": self.total("job"),
                "cache_count": self.count("cache"),
                "cache_bytes": self.total("cache"),
                "worker_count": self.count("worker"),
                "worker_bytes": self.total("worker"),
                "total_bytes": self.total(),
            },
        }


def _job_is_safe(folder: Path, cutoff: float) -> bool:
    """A finished job's folder, old enough, whose outputs have all reached the Mac (as far as the
    helper can tell)."""
    try:
        meta = json.loads((folder / "job.json").read_text("utf-8"))
    except (OSError, ValueError):
        meta = None
    if isinstance(meta, dict):
        if str(meta.get("state")) not in TERMINAL:
            return False
        when = meta.get("finished") or meta.get("created")
        if not isinstance(when, int | float) or when >= cutoff:
            return False
        outs = [o for o in meta.get("outputs") or [] if isinstance(o, str)]
        own = [o for o in outs if o.replace("\\", "/").startswith("jobs/")]
        # Outputs that exist only in this folder: never delete them before the Mac fetched them.
        if own and not (folder / PULLED_MARK).exists():
            return False
        return True
    # No readable job.json: go by the folder's own age.
    try:
        return folder.stat().st_mtime < cutoff
    except OSError:
        return False


def plan(root: Path, older_than_days: int, keep: Iterable[Path] = (), now: float | None = None) -> Plan:
    """What :func:`cleanup` would delete, with sizes (slow on big folders: run in a thread).

    ``keep``: folders that must stay whatever their age (jobs still waiting or running).
    """
    root = Path(root).resolve()
    now = time.time() if now is None else now
    days = max(1, int(older_than_days))
    cutoff = now - days * 86400
    keep_set = {os.path.normcase(os.path.abspath(k)) for k in keep}
    out = Plan(older_than_days=days)

    def kept(p: Path) -> bool:
        return os.path.normcase(os.path.abspath(p)) in keep_set

    jobs = root / "jobs"
    if _inside(root, jobs) and jobs.is_dir():
        for day in sorted(jobs.iterdir()):
            if not _inside(root, day) or not day.is_dir():
                continue
            for folder in day.iterdir():
                if not folder.is_dir() or not _inside(root, folder):
                    continue
                size = tree_size(folder)
                out.own_bytes["jobs"] += size
                if not kept(folder) and _job_is_safe(folder, cutoff):
                    out.items.append(Item("job", folder, size))

    cache = root / "cache"
    if _inside(root, cache) and cache.is_dir():
        for entry in cache.iterdir():
            if not entry.is_dir() or not _inside(root, entry):
                continue
            size = tree_size(entry)
            out.own_bytes["cache"] += size
            try:
                last = float(json.loads((entry / "manifest.json").read_text("utf-8")).get("last_used", 0))
            except (OSError, ValueError, TypeError, AttributeError):
                last = entry.stat().st_mtime
            if last < cutoff:
                out.items.append(Item("cache", entry, size))

    worker = root / "worker"
    if _inside(root, worker) and worker.is_dir():
        for d in worker.iterdir():
            if not d.is_dir() or not _inside(root, d):
                continue
            size = tree_size(d)
            out.own_bytes["worker"] += size
            try:
                old = d.stat().st_mtime < cutoff
            except OSError:
                old = False
            if old and not kept(d):
                out.items.append(Item("worker", d, size))
    return out


def cleanup(root: Path, older_than_days: int, keep: Iterable[Path] = (), now: float | None = None) -> dict:
    """Delete what :func:`plan` lists. Returns ``{"freed_bytes", "removed", "failed"}``."""
    root = Path(root).resolve()
    p = plan(root, older_than_days, keep, now)
    allowed = {"job": root / "jobs", "cache": root / "cache", "worker": root / "worker"}
    freed = removed = failed = 0
    for item in p.items:
        # Checked again right before deleting: only the allowed folders, and no links on the way.
        base = allowed[item.kind]
        parent = item.path.parent.parent if item.kind == "job" else item.path.parent
        if parent != base or not _inside(root, item.path):
            failed += 1
            continue
        try:
            remove_tree(item.path)
            removed += 1
            freed += item.bytes
        except OSError:
            failed += 1
            freed += max(0, item.bytes - tree_size(item.path))  # part of it may be gone
    return {"freed_bytes": freed, "removed": removed, "failed": failed}


def disk_report(
    root: Path, older_than_days: int = DEFAULT_OLDER_THAN_DAYS, keep: Iterable[Path] = ()
) -> dict:
    """The drives and PC Bridge's own files, for /status (slow: run in a background thread)."""
    root = Path(root).resolve()
    root_drive = drive_usage(root)
    sys_drive = drive_usage(system_drive())
    same = bool(root_drive and sys_drive and Path(root_drive["path"]) == Path(sys_drive["path"]))
    return {
        "root_drive": root_drive,
        "system_drive": None if same else sys_drive,
        **plan(root, older_than_days, keep).summary(),
        "at": time.time(),
    }
