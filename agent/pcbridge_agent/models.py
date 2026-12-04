# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""AI models on the PC: Ollama's models (from its own API) and ComfyUI's model files.

Everything here is slow-ish (local HTTP calls, a folder walk), so the app runs it in a worker
thread, caches the answer and never does it while answering ``/status``.

Deleting is narrow on purpose: an Ollama model goes through Ollama's own delete call, and a
ComfyUI file only when it is a plain file inside ComfyUI's ``models`` folder that the last scan
listed (exact relative path, no symlinks anywhere on the way, never a folder).
"""

from __future__ import annotations

import datetime as dt
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

OLLAMA_URL = "http://127.0.0.1:11434"
COMFY_URL = "http://127.0.0.1:8188"
MAX_FILES = 2000  # files listed per scan, biggest first: enough for any real ComfyUI install
SCAN_BUDGET_S = 10.0  # a scan stops here, so a huge or slow folder can't hold a thread for long
# Placeholder files ComfyUI ships in each empty folder ("put_checkpoints_here").
_PLACEHOLDER = re.compile(r"^put_.*_here$", re.IGNORECASE)
# Ollama model names: "llama3.2:3b", "hf.co/user/repo:Q4_K_M", "library/qwen2.5". Never starts
# with "-", so it can't be read as an option by `ollama pull`.
_OLLAMA_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._\-/:@]{0,199}$")


def valid_ollama_name(name: str) -> bool:
    return bool(_OLLAMA_NAME.match(name or "")) and ".." not in name


def _ollama_json(path: str, body: dict | None = None, method: str = "GET", timeout: float = 3) -> Any:
    """Ollama's local API (replaced in tests)."""
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        f"{OLLAMA_URL}{path}", data=data, method=method, headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:  # noqa: S310 - localhost only
        raw = resp.read()
    return json.loads(raw) if raw.strip() else None


def _iso_to_unix(text: str | None) -> float | None:
    """Ollama's ``modified_at`` ("2024-05-01T10:00:00.123456789-07:00") as Unix time."""
    if not text:
        return None
    # Python reads at most 6 digits of fractions; Ollama (Go) writes up to 9.
    text = re.sub(r"(\.\d{6})\d+", r"\1", text.strip()).replace("Z", "+00:00")
    try:
        return dt.datetime.fromisoformat(text).timestamp()
    except ValueError:
        return None


def ollama_models() -> dict:
    """``{"running": bool, "models": [{name, size, modified, loaded}]}``. Not running = no models."""
    try:
        tags = _ollama_json("/api/tags") or {}
    except (urllib.error.URLError, OSError, ValueError):
        return {"running": False, "models": []}
    try:
        ps = _ollama_json("/api/ps") or {}
        loaded = {m.get("name") or m.get("model") for m in ps.get("models", [])}
    except (urllib.error.URLError, OSError, ValueError):
        loaded = set()
    out = []
    for m in tags.get("models", []) or []:
        name = m.get("name") or m.get("model")
        if not name:
            continue
        out.append(
            {
                "name": name,
                "size": int(m.get("size") or 0),
                "modified": _iso_to_unix(m.get("modified_at")),
                "loaded": name in loaded,
            }
        )
    out.sort(key=lambda m: m["size"], reverse=True)
    return {"running": True, "models": out}


class OllamaError(Exception):
    """Ollama said no (or isn't running); the message is a full sentence for the user."""


def delete_ollama(name: str) -> None:
    if not valid_ollama_name(name):
        raise OllamaError(f"“{name}” isn't an Ollama model name.")
    try:
        # Newer Ollama reads "model", older "name": send both.
        _ollama_json("/api/delete", {"model": name, "name": name}, method="DELETE", timeout=30)
    except urllib.error.HTTPError as exc:
        if exc.code == 404:
            raise OllamaError(f"Ollama on the PC has no model called “{name}”.") from exc
        raise OllamaError(f"Ollama couldn't delete “{name}” (HTTP {exc.code}).") from exc
    except (urllib.error.URLError, OSError) as exc:
        raise OllamaError("Ollama isn't running on the PC, so the model can't be deleted now.") from exc


# ---- ComfyUI ---------------------------------------------------------------


def _comfy_folder_paths() -> dict | None:
    """ComfyUI's own list of model folders (only while it runs; replaced in tests)."""
    try:
        with urllib.request.urlopen(f"{COMFY_URL}/internal/folder_paths", timeout=2) as resp:  # noqa: S310
            return json.loads(resp.read() or b"null")
    except (urllib.error.URLError, OSError, ValueError):
        return None


def _candidates(root: Path) -> list[Path]:
    """Where ComfyUI usually lives: the desktop app, the portable zip, a git clone."""
    home = Path.home()
    drives = [Path(f"{d}:/") for d in "CDE"] if sys.platform == "win32" else []
    out = [home / "Documents" / "ComfyUI", home / "ComfyUI", root / "ComfyUI"]
    for d in drives:
        out += [d / "ComfyUI", d / "ComfyUI_windows_portable" / "ComfyUI"]
    out += [home / "Desktop" / "ComfyUI_windows_portable" / "ComfyUI"]
    return [p / "models" for p in out]


def find_models_dir(configured: str, root: Path, ask_comfy: bool = True) -> Path | None:
    """ComfyUI's ``models`` folder: the configured one, else the one ComfyUI reports while it runs,
    else the usual install places. None when there is no ComfyUI."""
    if configured:
        p = Path(configured)
        p = p if p.name.lower() == "models" else p / "models"
        return p if p.is_dir() else None
    if ask_comfy:
        paths = _comfy_folder_paths() or {}
        first = (paths.get("checkpoints") or [None])[0]
        if isinstance(first, str) and Path(first).name.lower() == "checkpoints":
            parent = Path(first).parent
            if parent.is_dir():
                return parent
    for p in _candidates(root):
        try:
            if p.is_dir():
                return p
        except OSError:
            continue
    return None


def scan_comfy(models_dir: Path, budget_s: float = SCAN_BUDGET_S, limit: int = MAX_FILES) -> list[dict]:
    """Every model file inside the subfolders of ``models_dir`` (checkpoints, loras, vae…), biggest
    first. Symlinked files and folders are skipped: they live somewhere else."""
    deadline = time.monotonic() + budget_s
    out: list[dict] = []
    try:
        with os.scandir(models_dir) as it:
            tops = sorted((e for e in it if e.is_dir(follow_symlinks=False)), key=lambda e: e.name)
    except OSError:
        return []
    for top in tops:
        for dirpath, dirnames, filenames in os.walk(top.path, followlinks=False):
            if time.monotonic() > deadline:
                break
            dirnames[:] = [d for d in dirnames if not d.startswith(".")]
            for name in filenames:
                if name.startswith(".") or _PLACEHOLDER.match(name):
                    continue
                full = os.path.join(dirpath, name)
                try:
                    st = os.lstat(full)
                except OSError:
                    continue
                if os.path.islink(full) or not os.path.isfile(full):
                    continue
                rel = Path(full).relative_to(models_dir).as_posix()
                out.append({"path": rel, "folder": top.name, "size": st.st_size, "modified": st.st_mtime})
    out.sort(key=lambda f: f["size"], reverse=True)
    return out[:limit]


class NotAllowed(Exception):
    """The path isn't a ComfyUI model file PC Bridge may delete; the message says why."""


def comfy_target(models_dir: Path, rel: str, listed: set[str]) -> Path:
    """The file ``rel`` names inside ``models_dir``, or :class:`NotAllowed`.

    Only an exact relative path from the last scan, with forward slashes, inside a subfolder; no
    ``..``, no absolute path, no symlink anywhere from the models folder down, never a folder.
    """
    if not rel or "\\" in rel or rel.startswith("/") or re.match(r"^[A-Za-z]:", rel):
        raise NotAllowed("Give the file's path inside ComfyUI's models folder, like “loras/x.safetensors”.")
    parts = tuple(rel.split("/"))  # not PurePosixPath: it would quietly drop "." parts
    if len(parts) < 2 or any(p in ("", ".", "..") for p in parts):
        raise NotAllowed("That isn't a model file inside one of ComfyUI's model folders.")
    if rel not in listed:
        raise NotAllowed("That file isn't in the list of ComfyUI models. Refresh the list and try again.")
    base = models_dir.resolve()
    cur = models_dir
    for p in parts:
        cur = cur / p
        if cur.is_symlink():
            raise NotAllowed("That file is a link to somewhere else, so PC Bridge won't delete it.")
    try:
        cur.resolve().relative_to(base)
    except ValueError as exc:
        raise NotAllowed("That file is outside ComfyUI's models folder.") from exc
    if not cur.is_file():
        raise NotAllowed("That isn't a file (or it's already gone).")
    return cur


def report(configured: str, root: Path) -> dict:
    """Everything the Mac's "AI models on the PC" card shows (blocking: run it in a thread)."""
    models_dir = find_models_dir(configured, root)
    comfy = None
    if models_dir is not None:
        files = scan_comfy(models_dir)
        comfy = {"dir": str(models_dir), "files": files}
    return {"ollama": ollama_models(), "comfy": comfy, "at": time.time()}
