# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Talk to the PC's own Syncthing (REST API on 127.0.0.1) to share folders with the Mac.

The Windows app starts Syncthing with ``--gui-address=127.0.0.1:8385 --gui-apikey=<key>`` and a home
folder inside ``PCBridge\\config\\syncthing``; the key is stored in settings.json.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

DEFAULT_IGNORES = [
    "node_modules",
    ".next",
    ".venv",
    "__pycache__",
    "(?d).DS_Store",
    "*.pcbridge-part",
    ".git",  # two computers writing one Git repo at once can corrupt it
    ".claude",  # each computer's own Claude Code settings and session state
    # Build leftovers Xcode, Swift, Android Studio, CocoaPods and Turbo rebuild on their own: each
    # build rewrote thousands of them, which kept Syncthing checking files around the clock.
    ".build",
    "DerivedData",
    "ios/build",
    "ios/Pods",
    "android/build",
    "android/**/build",
    ".gradle",
    ".kotlin",
    ".cxx",
    ".turbo",
    ".expo",
    "xcuserdata",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
]

# Overwritten or deleted files go to the folder's .stversions bin for 14 days instead of vanishing.
VERSIONING = {"type": "trashcan", "params": {"cleanoutDays": "14"}}
# Seconds Syncthing waits after a change before sending it (its default). Builds and renders change
# thousands of files in bursts; at 2 s Syncthing re-scanned after every burst. Jobs don't wait for
# this: the Mac sends any input the PC doesn't have yet before a job runs.
WATCH_DELAY_S = 10
# Full rescans are only a safety net (the file watcher reports changes as they happen). Every
# minute on a 100+ GB folder kept the PC re-checking files instead of copying new ones.
RESCAN_S = 6 * 3600
# Code and scripts (small) reach the PC before big videos, so jobs can start sooner.
PULL_ORDER = "smallestFirst"


class SyncthingError(RuntimeError):
    pass


class SyncthingNotRunning(SyncthingError):
    """Nothing listens on Syncthing's address (as opposed to slow or not answering)."""


def _refused(exc: BaseException) -> bool:
    return isinstance(exc, ConnectionRefusedError) or isinstance(
        getattr(exc, "reason", None), ConnectionRefusedError
    )


class Syncthing:
    def __init__(self, api_key: str, base: str = "http://127.0.0.1:8385", opener=None):
        self.base = base.rstrip("/")
        self.key = api_key
        self._open = opener or urllib.request.urlopen

    def _call(self, method: str, path: str, body=None, timeout: float = 10):
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(
            self.base + path,
            data=data,
            method=method,
            headers={"X-API-Key": self.key, "Content-Type": "application/json"},
        )
        try:
            with self._open(req, timeout=timeout) as r:
                raw = r.read().decode()
                return json.loads(raw) if raw.strip() else None
        except (urllib.error.URLError, OSError) as exc:
            if _refused(exc):
                raise SyncthingNotRunning(f"Syncthing isn't running on the PC: {exc}") from exc
            raise SyncthingError(f"Syncthing isn't responding on the PC: {exc}") from exc

    def ping(self, timeout: float = 15) -> float:
        """Seconds Syncthing took to answer its cheapest call (for the Mac's health check)."""
        start = time.monotonic()
        self._call("GET", "/rest/system/ping", timeout=timeout)
        return time.monotonic() - start

    def restart(self, timeout: float = 10) -> None:
        """Ask Syncthing to restart itself (it saves its state and starts again in place)."""
        self._call("POST", "/rest/system/restart", timeout=timeout)

    def device_id(self) -> str:
        return self._call("GET", "/rest/system/status")["myID"]

    def scan(self, folder: str, subs: list[str], timeout: float = 5) -> None:
        """Look at these subfolders now (``""`` = all of it) instead of when the watcher gets to it."""
        query = urllib.parse.urlencode([("folder", folder), *(("sub", s) for s in subs if s)])
        self._call("POST", f"/rest/db/scan?{query}", timeout=timeout)

    def add_device(self, device_id: str, name: str, address: str = "dynamic") -> None:
        self._call(
            "PUT",
            f"/rest/config/devices/{device_id}",
            {
                "deviceID": device_id,
                "name": name,
                "addresses": [address],
                "autoAcceptFolders": False,
            },
        )

    def share_folder(self, folder_id: str, label: str, path: Path, devices: list[str]) -> None:
        path.mkdir(parents=True, exist_ok=True)
        self._call(
            "PUT",
            f"/rest/config/folders/{folder_id}",
            {
                "id": folder_id,
                "label": label,
                "path": str(path),
                "type": "sendreceive",
                "devices": [{"deviceID": d} for d in devices],
                "fsWatcherEnabled": True,
                "fsWatcherDelayS": WATCH_DELAY_S,
                "rescanIntervalS": RESCAN_S,
                "order": PULL_ORDER,
                # Windows + many small files: syncing each file to disk one by one is very slow,
                # and Syncthing re-checks anything lost in a crash anyway.
                "disableFsync": True,
                "versioning": VERSIONING,
            },
        )
        self._call("POST", f"/rest/db/ignores?folder={folder_id}", {"ignore": DEFAULT_IGNORES})


def folder_id(name: str) -> str:
    safe = "".join(c if c.isalnum() else "-" for c in name.lower()).strip("-")
    return f"pcbridge-{safe or 'shared'}"


def listener_pid(netstat: str, port: int) -> int | None:
    """The process listening on 127.0.0.1:``port`` in ``netstat -ano -p TCP`` output (Windows)."""
    for line in netstat.splitlines():
        parts = line.split()
        # The state word is translated on non-English Windows; a listener's remote end is always ":0".
        if len(parts) >= 5 and parts[0] == "TCP" and (parts[3] == "LISTENING" or parts[2].endswith(":0")):
            if re.fullmatch(rf"(127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):{port}", parts[1]) and parts[4].isdigit():
                return int(parts[4])
    return None


def _run(argv: list[str]) -> str:
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    try:
        return subprocess.run(argv, capture_output=True, text=True, timeout=15, creationflags=flags).stdout
    except (OSError, subprocess.SubprocessError):
        return ""


def stop_listener(port: int = 8385) -> int | None:
    """Stop the Syncthing that holds ``port`` when it no longer answers its API. PC Bridge on the PC
    (and Syncthing's own monitor process) start it again, the same way as at startup. Only ever stops
    a process named syncthing. Returns its process id, or None when there was nothing to stop."""
    if sys.platform != "win32":
        return None
    pid = listener_pid(_run(["netstat", "-ano", "-p", "TCP"]), port)
    if pid is None:
        return None
    name = _run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"]).lower()
    if "syncthing" not in name:
        return None
    _run(["taskkill", "/PID", str(pid), "/T", "/F"])
    return pid
