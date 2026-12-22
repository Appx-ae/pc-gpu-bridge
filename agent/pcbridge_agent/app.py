# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""FastAPI application: the PC side of PC Bridge."""

from __future__ import annotations

import asyncio
import json
import logging
import math
import os
import platform
import shutil
import socket
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from collections import OrderedDict
from collections.abc import Iterable
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Any

from fastapi import Depends, FastAPI, File, Form, Header, HTTPException, UploadFile
from fastapi.responses import FileResponse, JSONResponse, StreamingResponse
from pydantic import BaseModel, Field

from . import __fingerprint__, __home__, __license__, __version__, programs
from . import disk as disk_mod
from . import files as files_mod
from . import models as models_mod
from . import power as power_mod
from . import syncthing as syncthing_mod
from ._build import BUILD
from .cache import ResultCache, cache_key
from .cleanup import cleanup_old
from .config import PathOutsideRoot, Settings, check_argv_paths, resolve_claude, safe_path
from .gpu import GpuHistory, query_gpus
from .jobs import MAX_IDLE_MINS, TERMINAL, Job, JobQueue, exit_event, idle_secs, parse_at_local
from .memory import memory_info
from .pairing import PairingStore
from .syncthing import Syncthing, SyncthingError, SyncthingNotRunning, folder_id

log = logging.getLogger(__name__)

TOOLS = ("ffmpeg", "ffprobe", "python", "claude", "blender", "docker", "node", "npm", "pnpm", "ollama", "git")
TORCH_CHECK_S = 60.0  # how long /status reuses its "is PyTorch installed?" answer
# /status answers at once with the last known programs and cache size, and refreshes them in the
# background when older than this. Checking them (starting Python to look for PyTorch, walking the
# cache folder) can take many seconds while a big job keeps the PC busy, and the apps would then
# take the slow answer for "the helper isn't running" and show red.
SLOW_STATUS_S = 30.0
WARM_S = 10.0  # how often /status re-asks Ollama and ComfyUI what is loaded
# Drive space is read every DISK_S; the size of PC Bridge's own files (a walk of its folders)
# every DISK_SIZES_S. Both in the background, never while answering /status.
DISK_S = 60.0
DISK_SIZES_S = 10 * 60.0
MODELS_S = 10 * 60.0  # the AI model list is looked at again when older than this (and asked for)
SYNC_PING_TIMEOUT_S = 15.0  # longer than the Mac's 5 s "slow" mark, so slow can be told from down
SYNC_NOW_S = 4.0  # longest a finished job waits for Syncthing to look at its files (it may be busy)
COMFY_URL = "http://127.0.0.1:8188"
COMFY_POLL_S = 1.0
COMFY_STOP_WAIT_S = 30.0  # after a timeout or cancel, how long to wait for ComfyUI to let go of the GPU
# How long ComfyUI may keep failing to answer (busy loading a model, a bad reply) before we give up.
COMFY_UNANSWERED_S = 120.0


class FileEntry(BaseModel):
    path: str
    size: int


class FilesCheckRequest(BaseModel):
    # Relative to the PC root, like every other path the Mac sends.
    files: list[FileEntry] = Field(default_factory=list, max_length=200_000)


class FilesListRequest(BaseModel):
    path: str
    skip: list[str] = Field(default_factory=list, max_length=200)  # folder names left out


class FileContents(BaseModel):
    path: str
    mtime: float
    sha256: str


class FilesVerifyRequest(BaseModel):
    files: list[FileContents] = Field(default_factory=list, max_length=100_000)


class FileSeen(BaseModel):
    path: str
    size: int
    mtime: float


class FilesRemoveRequest(BaseModel):
    files: list[FileSeen] = Field(default_factory=list, max_length=100_000)


class InstallRequest(BaseModel):
    program: str
    stream: bool = True


class RunRequest(BaseModel):
    argv: list[str] = Field(min_length=1)
    cwd: str = "workspace"
    name: str | None = None
    gpu: bool = True
    inputs: list[str] = Field(default_factory=list)
    cache: bool = True
    env: dict[str, str] = Field(default_factory=dict)
    stream: bool = True
    reason: str = ""  # why the Mac sent it here, shown on the job's card
    # Run later (all optional; older Macs leave them out): a Unix time, or a PC-local time such as
    # "01:00" or "2026-12-05T01:00", and/or minutes without keyboard/mouse input on the PC.
    start_after: float | None = None
    at_local: str | None = None
    when_idle_mins: float | None = Field(default=None, ge=1, le=MAX_IDLE_MINS)


class ScheduleRequest(BaseModel):
    """Hold a job that hasn't started. Nothing set (or ``clear``) = run it as normal again."""

    start_after: float | None = None
    at_local: str | None = None
    when_idle_mins: float | None = Field(default=None, ge=1, le=MAX_IDLE_MINS)
    clear: bool = False


class PullRequest(BaseModel):
    name: str = Field(min_length=1, max_length=200)


class ComfyDeleteRequest(BaseModel):
    path: str = Field(min_length=1, max_length=1000)


class CleanupRequest(BaseModel):
    older_than_days: int = Field(default=disk_mod.DEFAULT_OLDER_THAN_DAYS, ge=1, le=3650)


def _start_after(start_after: float | None, at_local: str | None) -> float | None:
    """The Unix time a held job may start, from either form (422 for a time that can't be read)."""
    if at_local:
        try:
            return parse_at_local(at_local)
        except ValueError as exc:
            raise HTTPException(
                422, f"Can't read the time “{at_local}”: use HH:MM or an ISO date and time"
            ) from exc
    return start_after or None


class DelegateRequest(BaseModel):
    task: str = Field(min_length=1)
    name: str | None = None
    files: list[str] = Field(default_factory=list)  # workspace-relative files copied into the worker dir
    stream: bool = True


class PairRequest(BaseModel):
    code: str
    device_name: str = "Mac"
    device_id: str | None = None


class ClaimRequest(BaseModel):
    device_id: str
    device_name: str = "Mac"


class ShareRequest(BaseModel):
    mac_device_id: str
    mac_name: str = "Mac"
    folders: list[str]  # folder names inside workspace/


class OllamaChat(BaseModel):
    model: str
    messages: list[dict[str, Any]]
    options: dict[str, Any] = Field(default_factory=dict)


class KeepAwake(BaseModel):
    minutes: float = Field(default=30, ge=0, le=120)


class ComfyRequest(BaseModel):
    workflow: dict[str, Any]
    timeout: float = 600


def _mac_address() -> str:
    n = uuid.getnode()
    return ":".join(f"{(n >> s) & 0xFF:02x}" for s in range(40, -1, -8))


def _quick_json(url: str) -> Any:
    """GET a local service's JSON with a one-second limit (for status lines, never for jobs)."""
    with urllib.request.urlopen(url, timeout=1) as resp:
        return json.loads(resp.read() or b"null")


def _http_json(url: str, body: dict | None = None, timeout: float = 600) -> Any:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:  # noqa: S310 - localhost only
        raw = r.read().decode()
    return json.loads(raw) if raw.strip() else None  # ComfyUI answers some POSTs with no body


def _comfy_running(base: str, pid: str) -> bool:
    q = _http_json(f"{base}/queue", None, 10) or {}
    return any(len(item) > 1 and item[1] == pid for item in q.get("queue_running", []))


def _comfy_stop(base: str, pid: str, wait: float) -> None:
    """Best effort: drop our prompt from ComfyUI's queue, or interrupt it and wait until it stops.

    Blocking: run it in a worker thread. Only our prompt is touched, never someone else's.
    """
    try:
        if not _comfy_running(base, pid):
            _http_json(f"{base}/queue", {"delete": [pid]}, 10)
            return
        _http_json(f"{base}/interrupt", {"prompt_id": pid}, 10)
        deadline = time.monotonic() + wait
        while time.monotonic() < deadline and _comfy_running(base, pid):
            time.sleep(COMFY_POLL_S)
    except (urllib.error.URLError, OSError, ValueError, TypeError, AttributeError):
        pass


def _comfy_error(entry: dict) -> str | None:
    """ComfyUI's own error message when a prompt failed, else None."""
    status = entry.get("status") or {}
    if status.get("status_str") != "error":
        return None
    for msg in status.get("messages") or []:
        if isinstance(msg, list) and len(msg) > 1 and msg[0] == "execution_error":
            data = msg[1] if isinstance(msg[1], dict) else {}
            node = data.get("node_type") or data.get("node_id") or "a node"
            return f"{node}: {data.get('exception_message', 'unknown error')}".strip()
    return "the workflow failed"


class WarmModels:
    """Keep up to N Ollama models loaded in VRAM; evict least-recently-used."""

    def __init__(self, limit: int = 2):
        self.limit = limit
        self.models: OrderedDict[str, float] = OrderedDict()

    def touch(self, model: str) -> list[str]:
        self.models.pop(model, None)
        self.models[model] = time.time()
        evicted = []
        while len(self.models) > self.limit:
            old, _ = self.models.popitem(last=False)
            evicted.append(old)
        return evicted


def create_app(settings: Settings | None = None) -> FastAPI:
    settings = settings or Settings.load()
    root = settings.root_path
    pairing = PairingStore(root / "config")
    pairing.ensure_code()
    pairing.local_token()
    queue = JobQueue(root, settings.max_parallel_jobs, settings.light_lane)
    queue.load_history()  # the Jobs list survives restarts
    cache = ResultCache(root / "cache", root, int(settings.cache_max_gb * 1024**3))
    warm = WarmModels()
    pending_cache: dict[str, str] = {}

    torch_seen: dict[str, float | bool] = {}
    # AI models on the PC: built in a worker thread, cached, never on the /status path.
    models: dict[str, Any] = {"report": None, "at": -math.inf, "task": None, "dir": None}

    def sync_now(files: Iterable[Path]) -> None:
        """Have Syncthing look at these files at once, so it knows about finished files (and removed
        ones) before the Mac changes them again. Left to its watcher, that can be a minute later, and
        both computers changing the same file in between is what makes conflict copies."""
        if not settings.syncthing_api_key:
            return
        st = Syncthing(settings.syncthing_api_key, settings.syncthing_url)
        for name, subs in files_mod.by_shared_folder(root / "workspace", files).items():
            try:
                st.scan(folder_id(name), subs, SYNC_NOW_S)
            except SyncthingError as exc:
                log.info("the copy service didn't look at %s in time: %s", name, exc)
                return

    def on_finish(job: Job, changed: list[Path]) -> None:
        sync_now(changed)
        if job.kind == "install":
            torch_seen.clear()  # /status checks PyTorch again
            models["at"] = -math.inf  # a model download finished: list again when next asked
        key = pending_cache.pop(job.id, None)
        if key and not job.light:  # a light job collects no outputs: nothing to reuse
            cache.put(key, changed, job.exit_code or 0)

    queue.on_finish = on_finish

    def _ollama_unload_all() -> list[str]:
        """Ask Ollama to drop every model it holds in VRAM (no-op when Ollama isn't running)."""
        try:
            loaded = _http_json("http://127.0.0.1:11434/api/ps", None, 2) or {}
        except (urllib.error.URLError, OSError, ValueError):
            return []
        names = [m.get("name") or m.get("model") for m in loaded.get("models", [])]
        for name in filter(None, names):
            try:
                _http_json("http://127.0.0.1:11434/api/generate", {"model": name, "keep_alive": 0}, 10)
            except (urllib.error.URLError, OSError, ValueError):
                pass
        return [n for n in names if n]

    async def before_gpu(job: Job) -> None:
        # A GPU job gets the whole card: Ollama models loaded for chats would otherwise hold VRAM.
        if job.kind == "install":
            return
        unloaded = await asyncio.to_thread(_ollama_unload_all)
        if unloaded:
            warm.models.clear()
            job.emit(
                {"type": "stderr", "data": f"[PC Bridge] freed GPU memory: unloaded {', '.join(unloaded)}\n"}
            )

    queue.before_gpu = before_gpu

    def active_jobs() -> int:
        return sum(1 for j in list(queue.jobs.values()) if j.state not in TERMINAL)

    def last_job_activity() -> float:
        times = [t for j in list(queue.jobs.values()) for t in (j.created, j.started, j.finished) if t]
        return max(times, default=0.0)

    sleeper = power_mod.IdleSleeper(
        root,
        settings.sleep_when_idle,
        max(1, settings.sleep_idle_mins),
        active_jobs=active_jobs,
        last_job_activity=last_job_activity,
        awake_until=lambda: queue.awake_until,
        input_idle_secs=idle_secs,
    )

    @asynccontextmanager
    async def lifespan(_app: FastAPI):
        cleanup_old(root, settings.cleanup_days)

        async def daily():
            while True:
                await asyncio.sleep(24 * 3600)
                await asyncio.to_thread(cleanup_old, root, settings.cleanup_days)
                await asyncio.to_thread(cache.enforce_cap)

        async def stay_awake():
            while True:
                queue.refresh_awake()  # lets Windows sleep again once a lease runs out
                await asyncio.sleep(30)

        async def idle_sleep():
            while True:
                await asyncio.sleep(power_mod.CHECK_S)
                try:
                    await asyncio.to_thread(sleeper.tick)
                except Exception as exc:  # noqa: BLE001 - keep checking
                    log.warning("idle sleep check failed: %s", exc)

        loops = [daily, stay_awake, _app.state.watch_disk]
        if settings.sleep_when_idle:
            loops.append(idle_sleep)
        tasks = [asyncio.get_running_loop().create_task(t()) for t in loops]
        yield
        for task in tasks:
            task.cancel()

    app = FastAPI(title="PC Bridge Agent", version=__version__, lifespan=lifespan)
    app.state.settings = settings
    app.state.queue = queue
    app.state.pairing = pairing
    app.state.cache = cache
    app.state.sleeper = sleeper

    def auth(authorization: str | None = Header(default=None)) -> None:
        token = (authorization or "").removeprefix("Bearer ").strip()
        if not pairing.verify(token):
            raise HTTPException(401, "Not paired: missing or wrong token")

    @app.exception_handler(PathOutsideRoot)
    async def _outside(_, exc: PathOutsideRoot):
        return JSONResponse({"detail": str(exc)}, status_code=403)

    # ---- public ----------------------------------------------------------
    @app.get("/health")
    async def health():
        return {
            "ok": True,
            "service": "pcbridge-agent",
            "version": __version__,
            "license": __license__,
            "home": __home__,
            "origin": __fingerprint__,
            "build": f"{BUILD['short']} {BUILD['date']}",
        }

    @app.post("/pair")
    async def pair(req: PairRequest):
        token = pairing.redeem(req.code, req.device_name, req.device_id)
        if not token:
            raise HTTPException(403, "That code is wrong or expired. Check the code on the PC screen.")
        return {
            "token": token,
            "hostname": socket.gethostname(),
            "root": str(root),
            "mac_address": settings.mac_address or _mac_address(),
            "platform": platform.platform(),
            "version": __version__,
        }

    # ---- authenticated ---------------------------------------------------
    def _token(authorization: str | None) -> str:
        return (authorization or "").removeprefix("Bearer ").strip()

    @app.post("/pair/claim", dependencies=[Depends(auth)])
    async def pair_claim(req: ClaimRequest, authorization: str | None = Header(default=None)):
        """A Mac tags its own entry with its device id; older duplicates of it are removed."""
        return {"removed": pairing.claim(_token(authorization), req.device_id, req.device_name)}

    @app.post("/pair/forget", dependencies=[Depends(auth)])
    async def pair_forget(authorization: str | None = Header(default=None)):
        """A Mac unpairing itself: its token stops working."""
        return {"forgotten": pairing.forget(_token(authorization))}

    @app.get("/pair/devices", dependencies=[Depends(auth)])
    async def pair_devices():
        return {"devices": pairing.devices()}

    @app.delete("/pair/devices/{index}", dependencies=[Depends(auth)])
    async def pair_remove(index: int, authorization: str | None = Header(default=None)):
        if not pairing.is_local(_token(authorization)):
            raise HTTPException(403, "Only PC Bridge on the PC itself can remove paired Macs.")
        if not pairing.remove(index):
            raise HTTPException(404, "No paired Mac with that number.")
        return {"devices": pairing.devices()}

    @app.post("/pair/new", dependencies=[Depends(auth)])
    async def pair_new():
        """Fresh pairing code (used by the PC's own app via its local token)."""
        return {"code": pairing.new_code(), "expires_in": 15 * 60}

    @app.get("/pair/code", dependencies=[Depends(auth)])
    async def pair_code():
        code = pairing.ensure_code()
        cur = pairing.current_code() or {}
        left = max(0, int(float(cur.get("expires", 0)) - pairing.clock())) if cur else 15 * 60
        return {"code": code, "expires_in": left}

    peer_memory: dict[str, Any] = {}

    def tools_present() -> dict[str, bool]:
        # Same lookups as /programs, so Blender (not on PATH) counts once it's installed.
        found = {t: bool(programs.locate(t)) for t in TOOLS}
        found["claude"] = bool(resolve_claude(settings.claude_cmd))
        if time.monotonic() - float(torch_seen.get("at", -math.inf)) > TORCH_CHECK_S:
            torch_seen["ok"] = programs.is_installed(programs.CATALOG["pytorch"])
            torch_seen["at"] = time.monotonic()
        found["pytorch"] = bool(torch_seen["ok"])
        # Whisper is a Python package too: same occasional check (the Mac's Transcribe action asks).
        if time.monotonic() - float(torch_seen.get("whisper_at", -math.inf)) > TORCH_CHECK_S:
            torch_seen["whisper"] = programs.is_installed(programs.CATALOG["whisper"])
            torch_seen["whisper_at"] = time.monotonic()
        found["whisper"] = bool(torch_seen["whisper"])
        return found

    def docker_running() -> int | None:
        """How many Docker containers are running (None when Docker isn't installed or isn't started)."""
        exe = shutil.which("docker")
        if not exe:
            return None
        try:
            out = subprocess.run([exe, "ps", "-q"], capture_output=True, text=True, timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            return None
        return len(out.stdout.split()) if out.returncode == 0 else None

    slow: dict[str, Any] = {"at": -math.inf, "cache_bytes": 0, "tools": {}, "docker": None, "task": None}

    async def refresh_slow() -> None:
        try:
            cache_bytes, tools, docker = await asyncio.to_thread(
                lambda: (cache.size(), tools_present(), docker_running())
            )
            slow.update(cache_bytes=cache_bytes, tools=tools, docker=docker, at=time.monotonic())
        except Exception as exc:  # noqa: BLE001 - keep the last answer; try again next time
            log.warning("status refresh failed: %s", exc)
            slow["at"] = time.monotonic()

    async def slow_status() -> tuple[int, dict[str, bool]]:
        if slow["at"] == -math.inf:
            await refresh_slow()  # the very first answer has nothing to fall back on
        elif time.monotonic() - slow["at"] > SLOW_STATUS_S and not (slow["task"] and not slow["task"].done()):
            slow["task"] = asyncio.create_task(refresh_slow())
        return slow["cache_bytes"], slow["tools"]

    def warm_now() -> list[dict]:
        """What is loaded and ready on this PC right now: Ollama models in memory, ComfyUI, Docker."""
        out: list[dict] = []
        try:
            loaded = _quick_json("http://127.0.0.1:11434/api/ps") or {}
            for m in loaded.get("models", []):
                name = m.get("name") or m.get("model")
                if name:
                    out.append({"kind": "ollama", "label": f"Ollama · {name}"})
        except (urllib.error.URLError, OSError, ValueError):
            pass
        try:
            _quick_json(f"{COMFY_URL}/system_stats")
            out.append({"kind": "comfy", "label": "ComfyUI · ready"})
        except (urllib.error.URLError, OSError, ValueError):
            pass
        if slow.get("docker"):
            out.append({"kind": "docker", "label": f"Docker · {slow['docker']} running"})
        return out

    # Asking Ollama and ComfyUI can take seconds when they aren't running (Windows waits on a
    # refused local connection), so /status answers with the last result and refreshes it in the
    # background, at most every WARM_S seconds.
    warm: dict[str, Any] = {"at": -math.inf, "list": [], "task": None}

    async def refresh_warm() -> None:
        try:
            warm["list"] = await asyncio.to_thread(warm_now)
        except Exception as exc:  # noqa: BLE001 - keep the last answer; try again next time
            log.warning("warm check failed: %s", exc)
        warm["at"] = time.monotonic()

    def warm_status() -> list[dict]:
        busy = warm["task"] and not warm["task"].done()
        if not busy and time.monotonic() - warm["at"] > WARM_S:
            warm["task"] = asyncio.create_task(refresh_warm())
        return warm["list"]

    disk: dict[str, Any] = {"report": None, "sizes_at": -math.inf, "lock": asyncio.Lock()}

    def active_folders() -> list[Path]:
        """Folders of jobs still waiting or running: never cleaned up, whatever their age."""
        out: list[Path] = []
        for j in list(queue.jobs.values()):
            if j.state not in TERMINAL:
                out += [j.folder, root / "worker" / j.id]
        return out

    async def refresh_disk(sizes: bool) -> None:
        try:
            if sizes or disk["report"] is None:
                report = await asyncio.to_thread(disk_mod.disk_report, root, keep=active_folders())
                disk["sizes_at"] = time.monotonic()
            else:
                drives = await asyncio.to_thread(
                    lambda: (disk_mod.drive_usage(root), disk_mod.drive_usage(disk_mod.system_drive()))
                )
                report = {**disk["report"], "root_drive": drives[0]}
                if disk["report"].get("system_drive") is not None:
                    report["system_drive"] = drives[1]
            disk["report"] = report
        except Exception as exc:  # noqa: BLE001 - keep the last answer; try again next time
            log.warning("disk check failed: %s", exc)

    async def watch_disk() -> None:
        while True:
            async with disk["lock"]:
                await refresh_disk(time.monotonic() - disk["sizes_at"] > DISK_SIZES_S)
            await asyncio.sleep(DISK_S)

    app.state.watch_disk = watch_disk

    @app.post("/cleanup", dependencies=[Depends(auth)])
    async def cleanup(req: CleanupRequest):
        """Delete only PC Bridge's own old files (see :mod:`disk`). Returns the bytes freed."""
        async with disk["lock"]:
            result = await asyncio.to_thread(disk_mod.cleanup, root, req.older_than_days, active_folders())
            await refresh_disk(True)
        return {"ok": True, **result}

    @app.get("/status", dependencies=[Depends(auth)])
    async def status():
        running = [queue.jobs[j].summary() for j in queue.running if j in queue.jobs]
        mem = await asyncio.to_thread(memory_info)
        cache_bytes, tools = await slow_status()
        warm_list = warm_status()
        return {
            "ok": True,
            "hostname": socket.gethostname(),
            "root": str(root),
            "version": __version__,
            "queue_depth": queue.queue_depth(),
            "queue_eta_secs": queue.queue_eta_secs(),
            "awake_until": queue.awake_until or None,
            "waiting": len(queue.waiting),
            "scheduled": queue.scheduled_count(),
            "running": running,
            "max_parallel_jobs": settings.max_parallel_jobs,
            "light_lane": settings.light_lane,
            "cache_bytes": cache_bytes,
            "memory": mem,
            "tools": tools,
            "devices": pairing.devices(),
            "peer_memory": peer_memory or None,
            "warm": warm_list,
            "disk": disk["report"],
            "power": sleeper.status(),
        }

    @app.post("/keep-awake", dependencies=[Depends(auth)])
    async def keep_awake_lease(req: KeepAwake):
        until = queue.lease(req.minutes * 60)
        return {"ok": True, "awake_until": until}

    @app.post("/power/woken", dependencies=[Depends(auth)])
    async def power_woken():
        """The Mac woke this PC with Wake-on-LAN: sleeping when idle is safe from now on."""
        await asyncio.to_thread(sleeper.confirm_wake, time.time())
        return {"ok": True}

    @app.post("/peer/memory", dependencies=[Depends(auth)])
    async def report_peer_memory(body: dict[str, Any]):
        """The Mac reports its own free RAM so the PC app can show Mac vs PC side by side."""
        keep = ("total_bytes", "available_bytes", "pressure", "free_percent")
        peer_memory.clear()
        peer_memory.update({k: body[k] for k in keep if k in body})
        peer_memory["ts"] = time.time()
        return {"ok": True}

    gpu_hist = GpuHistory()
    gpu_watch: dict[str, Any] = {"task": None}

    async def read_gpu() -> dict:
        result = await asyncio.to_thread(query_gpus, settings.nvidia_smi_cmd)
        gpu_hist.add(result, time.monotonic())
        gpu_hist.cmd = settings.nvidia_smi_cmd
        return result

    async def watch_gpu() -> None:
        # One reading a second while an app is showing the GPU graph, then stop (nvidia-smi isn't free).
        while time.monotonic() < gpu_hist.watched_until:
            try:
                await read_gpu()
            except Exception as exc:  # noqa: BLE001 - keep sampling
                log.debug("gpu sample failed: %s", exc)
            await asyncio.sleep(1.0)

    @app.get("/gpu", dependencies=[Depends(auth)])
    async def gpu():
        now = time.monotonic()
        gpu_hist.watched_until = now + GpuHistory.WATCH_S
        if not (gpu_watch["task"] and not gpu_watch["task"].done()):
            gpu_watch["task"] = asyncio.create_task(watch_gpu())
        same_cmd = gpu_hist.cmd == settings.nvidia_smi_cmd
        fresh = gpu_hist.last is not None and now - gpu_hist.last_at < 1.0 and same_cmd
        result = gpu_hist.last if fresh else await read_gpu()
        return {**result, "history": gpu_hist.values(time.monotonic())}

    @app.get("/memory", dependencies=[Depends(auth)])
    async def memory():
        return await asyncio.to_thread(memory_info)

    @app.get("/jobs", dependencies=[Depends(auth)])
    async def jobs(limit: int = 50):
        items = sorted(queue.jobs.values(), key=lambda j: j.created, reverse=True)[:limit]
        return [j.summary() for j in items]

    @app.get("/jobs/{jid}", dependencies=[Depends(auth)])
    async def job(jid: str):
        j = queue.jobs.get(jid)
        if not j:
            raise HTTPException(404, "No such job")
        return j.summary()

    @app.get("/jobs/{jid}/events", dependencies=[Depends(auth)])
    async def job_events(jid: str, start: int = 0):
        j = queue.jobs.get(jid)
        if not j:
            raise HTTPException(404, "No such job")
        return _stream(j, start)

    @app.post("/jobs/{jid}/cancel", dependencies=[Depends(auth)])
    async def cancel(jid: str):
        if not await queue.cancel(jid):
            raise HTTPException(404, "Job not found or already finished")
        return {"ok": True}

    @app.post("/jobs/{jid}/schedule", dependencies=[Depends(auth)])
    async def schedule(jid: str, req: ScheduleRequest):
        """Run a job that hasn't started later: at a time, or once the PC is left alone."""
        if jid not in queue.jobs:
            raise HTTPException(404, "No such job")
        when = None if req.clear else _start_after(req.start_after, req.at_local)
        idle = None if req.clear else req.when_idle_mins
        job = await queue.schedule(jid, when, idle)
        if job is None:
            raise HTTPException(409, "That job has already started or finished")
        return job.summary()

    def _stream(job: Job, start: int = 0) -> StreamingResponse:
        async def gen():
            async for ev in job.follow(start):
                yield json.dumps(ev) + "\n"

        return StreamingResponse(gen(), media_type="application/x-ndjson")

    async def _finish(job: Job, stream: bool):
        if stream:
            return _stream(job)
        async for _ in job.follow():
            pass
        return {**job.summary(), "log": "".join(e.get("data", "") for e in job.events if "data" in e)}

    @app.post("/run", dependencies=[Depends(auth)])
    async def run(req: RunRequest):
        prog = Path(req.argv[0].replace("\\", "/")).stem.lower()
        if settings.allowlist and prog not in {a.lower() for a in settings.allowlist}:
            raise HTTPException(403, f"'{prog}' is not in the PC's allowed programs list")
        check_argv_paths(root, req.argv)
        cwd = safe_path(root, req.cwd)
        cwd.mkdir(parents=True, exist_ok=True)
        inputs = [safe_path(root, p) for p in req.inputs]
        inputs = [p for p in inputs if p.is_file()]

        start_after = _start_after(req.start_after, req.at_local)
        job = queue.create("run", req.name or prog, req.argv, cwd, gpu=req.gpu, env=req.env)
        job.reason = req.reason[:200]
        job.start_after, job.idle_mins = start_after, req.when_idle_mins
        if req.cache and inputs:
            key = await asyncio.to_thread(cache_key, req.argv, inputs)
            restored = await asyncio.to_thread(cache.get, key)
            if restored is not None:
                job.cached = True
                job.state = "done"
                job.exit_code = 0
                job.started = job.exited = job.finished = time.time()
                job.outputs = restored
                job.write_meta()
                job.emit({"type": "cached", "outputs": restored})
                job.emit(exit_event(job, 0))
                return await _finish(job, req.stream)
            pending_cache[job.id] = key
        await queue.submit(job)
        return await _finish(job, req.stream)

    # ---- AI models on the PC ---------------------------------------------------
    async def refresh_models() -> None:
        try:
            rep = await asyncio.to_thread(models_mod.report, settings.comfyui_dir, root)
            models["report"] = rep
            models["dir"] = Path(rep["comfy"]["dir"]) if rep.get("comfy") else None
        except Exception as exc:  # noqa: BLE001 - keep the last answer; try again next time
            log.warning("model list failed: %s", exc)
        models["at"] = time.monotonic()

    async def models_now(fresh: bool) -> dict:
        task = models["task"]
        if task and not task.done():
            await task  # one look at a time
        elif fresh or models["report"] is None:
            models["task"] = asyncio.create_task(refresh_models())
            await models["task"]
        elif time.monotonic() - models["at"] > MODELS_S:
            models["task"] = asyncio.create_task(refresh_models())  # answer now, look again behind it
        return models["report"] or {"ollama": {"running": False, "models": []}, "comfy": None}

    @app.get("/models", dependencies=[Depends(auth)])
    async def models_list(refresh: bool = False):
        """Ollama's models and ComfyUI's model files (cached; ``refresh`` looks again now)."""
        rep = await models_now(refresh)
        pulls = [
            j.summary()
            for j in list(queue.jobs.values())
            if j.kind == "install" and j.name.startswith("download ") and j.state not in TERMINAL
        ]
        return {**rep, "pulls": pulls}

    @app.post("/models/ollama/pull", dependencies=[Depends(auth)])
    async def models_pull(req: PullRequest):
        """Download an Ollama model as a normal job in the install lane (its progress shows on Live)."""
        name = req.name.strip()
        if not models_mod.valid_ollama_name(name):
            raise HTTPException(422, f"“{name}” isn't an Ollama model name (like llama3.2:3b).")
        exe = await asyncio.to_thread(programs.locate, "ollama")
        if not exe:
            raise HTTPException(
                503,
                "Ollama isn't installed on the PC. "
                "Install it from PC Bridge on the PC → Settings → Programs.",
            )
        job_name = f"download {name}"
        for other in queue.jobs.values():  # clicked twice: follow the download already going
            if other.kind == "install" and other.name == job_name and other.state not in TERMINAL:
                return {"ok": True, "job": other.summary()}
        job = queue.create("install", job_name, [exe, "pull", name], root / "worker", gpu=False)
        await queue.submit(job)
        return {"ok": True, "job": job.summary()}

    @app.delete("/models/ollama/{name:path}", dependencies=[Depends(auth)])
    async def models_delete_ollama(name: str):
        try:
            await asyncio.to_thread(models_mod.delete_ollama, name)
        except models_mod.OllamaError as exc:
            raise HTTPException(409, str(exc)) from exc
        models["at"] = -math.inf
        await models_now(True)
        return {"ok": True}

    @app.delete("/models/comfy", dependencies=[Depends(auth)])
    async def models_delete_comfy(req: ComfyDeleteRequest):
        rep = await models_now(False)
        base = models["dir"]
        if base is None:
            raise HTTPException(404, "ComfyUI's models folder wasn't found on the PC.")
        listed = {f["path"] for f in (rep.get("comfy") or {}).get("files", [])}
        try:
            target = await asyncio.to_thread(models_mod.comfy_target, base, req.path, listed)
            size = target.stat().st_size
            await asyncio.to_thread(target.unlink)
        except models_mod.NotAllowed as exc:
            raise HTTPException(403, str(exc)) from exc
        except OSError as exc:
            raise HTTPException(409, f"Windows couldn't delete it (is ComfyUI using it?): {exc}") from exc
        log.info("deleted ComfyUI model %s (%d bytes) at the Mac's request", req.path, size)
        await models_now(True)
        return {"ok": True, "freed_bytes": size}

    # ---- programs on the PC ----------------------------------------------------
    @app.get("/programs", dependencies=[Depends(auth)])
    async def programs_list():
        def work():
            items = [
                {
                    "key": prog.key,
                    "name": prog.name,
                    "why": prog.why,
                    "size_gb": prog.size_gb,
                    "installed": programs.is_installed(prog),
                }
                for prog in programs.CATALOG.values()
            ]
            return {
                "programs": items,
                "free_gb": round(programs.free_gb(), 1),
                "drive": str(programs.system_drive()),
            }

        return await asyncio.to_thread(work)

    @app.post("/programs/install", dependencies=[Depends(auth)])
    async def programs_install(req: InstallRequest):
        slow["at"] = min(slow["at"], 0.0)  # report the new program soon after it lands
        prog = programs.lookup(req.program)
        if not prog:
            known = ", ".join(programs.CATALOG)
            raise HTTPException(
                404, f"PC Bridge can't install “{req.program}”. Programs it can install: {known}."
            )
        name = f"install {prog.name}"
        free = await asyncio.to_thread(programs.free_gb)
        needed = prog.size_gb + 2  # the download plus room to unpack it
        if 0 <= free < needed:
            drive = str(programs.system_drive()).rstrip("\\/")
            raise HTTPException(
                507, f"Not enough free space on the PC's {drive} drive for {prog.name}: "
                f"{free:.1f} GB free, about {math.ceil(needed)} GB needed. "
                "Free up some space on the PC, then try again."
            )  # fmt: skip
        try:
            argv = programs.install_argv(prog)
        except RuntimeError as exc:
            raise HTTPException(503, str(exc)) from exc
        # Clicked twice, or asked by both Claude and the PC app: follow the install already going.
        # No await between this check and queue.create, so two requests can't both pass it.
        for other in queue.jobs.values():
            if other.kind == "install" and other.name == name and other.state not in TERMINAL:
                return await _finish(other, req.stream)
        job = queue.create("install", name, argv, root / "worker", gpu=False)
        await queue.submit(job)
        return await _finish(job, req.stream)

    @app.post("/delegate", dependencies=[Depends(auth)])
    async def delegate(req: DelegateRequest):
        claude = resolve_claude(settings.claude_cmd) or settings.claude_cmd
        job = queue.create("delegate", req.name or req.task[:40], [], root / "worker", gpu=True)
        wdir = root / "worker" / job.id
        wdir.mkdir(parents=True, exist_ok=True)
        for rel in req.files:
            src = safe_path(root, rel)
            if src.is_file():
                shutil.copy2(src, wdir / src.name)
        job.cwd = wdir
        job.argv = [
            claude,
            "-p",
            req.task,
            "--output-format",
            "stream-json",
            "--verbose",
            *settings.delegate_args,
        ]
        await queue.submit(job)
        return await _finish(job, req.stream)

    @app.post("/files/check", dependencies=[Depends(auth)])
    async def files_check(req: FilesCheckRequest):
        """Which of these files the PC doesn't have yet (missing, or a different size)."""

        def work():
            missing = []
            for f in req.files:
                try:
                    p = safe_path(root, f.path)
                    if p.stat().st_size != f.size:
                        missing.append(f.path)
                except PathOutsideRoot:
                    continue
                except OSError:
                    missing.append(f.path)
            return {"missing": missing}

        return await asyncio.to_thread(work)

    @app.post("/files/list", dependencies=[Depends(auth)])
    async def files_list(req: FilesListRequest):
        """What this folder holds, for the Mac to compare with its own before a job."""
        return await asyncio.to_thread(files_mod.list_folder, safe_path(root, req.path), set(req.skip))

    @app.post("/files/verify", dependencies=[Depends(auth)])
    async def files_verify(req: FilesVerifyRequest):
        """Which of these files have other contents than on the Mac."""
        files = [(safe_path(root, f.path), f.sha256, f.mtime, f.path) for f in req.files]
        return {"different": await asyncio.to_thread(files_mod.different, files)}

    @app.post("/files/remove", dependencies=[Depends(auth)])
    async def files_remove(req: FilesRemoveRequest):
        """Files the user deleted on the Mac, that the folder copy hasn't deleted here yet."""
        workspace = root / "workspace"
        files = [(safe_path(root, f.path), f.size, f.mtime) for f in req.files]

        def work():
            removed = files_mod.remove(workspace, files)
            sync_now(removed)
            return {"removed": len(removed)}

        return await asyncio.to_thread(work)

    @app.post("/files/push", dependencies=[Depends(auth)])
    async def files_push(
        path: str = Form(...), file: UploadFile = File(...), mtime: float | None = Form(None)
    ):
        dest = safe_path(root, path)
        dest.parent.mkdir(parents=True, exist_ok=True)
        # Write next to it under a name Syncthing ignores, then swap it in, so a half-sent file
        # is never seen by a job or synced back to the Mac.
        part = dest.with_name(f"{dest.name}.{uuid.uuid4().hex[:8]}.pcbridge-part")
        try:
            with open(part, "wb") as f:
                while chunk := await file.read(1 << 20):
                    f.write(chunk)
            if mtime is not None:
                # Keep the Mac's modified time, like Syncthing does, so the copy counts as in sync.
                os.utime(part, (mtime, mtime))
            os.replace(part, dest)
        finally:
            part.unlink(missing_ok=True)
        return {"ok": True, "path": dest.relative_to(root).as_posix(), "bytes": dest.stat().st_size}

    @app.get("/files/stat", dependencies=[Depends(auth)])
    async def files_stat(path: str):
        p = safe_path(root, path)
        if not p.is_file():
            return {"exists": False}
        st = p.stat()
        return {"exists": True, "size": st.st_size, "mtime": st.st_mtime}

    @app.get("/files/pull", dependencies=[Depends(auth)])
    async def files_pull(path: str):
        src = safe_path(root, path)
        if not src.is_file():
            raise HTTPException(404, "File not found on the PC")
        disk_mod.mark_pulled(root, src)  # a job's own output reached the Mac: its folder may be cleaned up
        return FileResponse(src, filename=src.name)

    @app.post("/files/speedtest", dependencies=[Depends(auth)])
    async def speedtest(file: UploadFile = File(...)):
        start = time.perf_counter()
        n = 0
        while chunk := await file.read(1 << 20):
            n += len(chunk)
        return {"bytes": n, "server_seconds": time.perf_counter() - start}

    @app.get("/files/speedtest", dependencies=[Depends(auth)])
    async def speedtest_down(mb: int = 20):
        mb = max(1, min(mb, 200))

        async def gen():
            block = b"\0" * (1 << 20)
            for _ in range(mb):
                yield block

        return StreamingResponse(gen(), media_type="application/octet-stream")

    # ---- Syncthing pairing -------------------------------------------------
    def _syncthing() -> Syncthing:
        if not settings.syncthing_api_key:
            raise HTTPException(503, "Syncthing isn't set up on the PC yet (open PC Bridge on the PC)")
        return Syncthing(settings.syncthing_api_key, settings.syncthing_url)

    @app.get("/syncthing/info", dependencies=[Depends(auth)])
    async def syncthing_info():
        try:
            return {"device_id": await asyncio.to_thread(_syncthing().device_id)}
        except SyncthingError as exc:
            raise HTTPException(503, str(exc)) from exc

    @app.post("/syncthing/share", dependencies=[Depends(auth)])
    async def syncthing_share(req: ShareRequest):
        st = _syncthing()

        def work():
            pc_id = st.device_id()
            st.add_device(req.mac_device_id, req.mac_name)
            shared = []
            for name in req.folders:
                path = safe_path(root, f"workspace/{name}")
                st.share_folder(folder_id(name), name, path, [req.mac_device_id, pc_id])
                shared.append({"id": folder_id(name), "name": name, "path": str(path)})
            return {"pc_device_id": pc_id, "folders": shared}

        try:
            return await asyncio.to_thread(work)
        except SyncthingError as exc:
            raise HTTPException(503, str(exc)) from exc

    # ---- copy service health (the Mac checks it once a minute) ----------
    @app.get("/sync/health", dependencies=[Depends(auth)])
    async def sync_health():
        if not settings.syncthing_api_key:
            return {"state": "not_set_up"}
        st = Syncthing(settings.syncthing_api_key, settings.syncthing_url)
        try:
            secs = await asyncio.to_thread(st.ping, SYNC_PING_TIMEOUT_S)
        except SyncthingNotRunning:
            return {"state": "not_running"}
        except SyncthingError as exc:
            return {"state": "failed", "error": str(exc)}
        return {"state": "answered", "secs": round(secs, 3)}

    @app.post("/sync/restart", dependencies=[Depends(auth)])
    async def sync_restart():
        """Only when the user clicks "Restart it on the PC" on the Mac."""
        st = _syncthing()
        try:
            await asyncio.to_thread(st.restart)
            return {"restarted": True, "how": "asked", "message": "The copy service on the PC is restarting."}
        except SyncthingError:
            pass  # not answering: stop it below so it starts again fresh
        port = urllib.parse.urlparse(settings.syncthing_url).port or 8385
        pid = await asyncio.to_thread(syncthing_mod.stop_listener, port)
        if pid is None:
            raise HTTPException(
                503,
                "The copy service isn't running on the PC, so there was nothing to restart. PC Bridge on "
                "the PC starts it again within a minute while it's open; if it stays off, open PC Bridge "
                "on the PC.",
            )
        return {
            "restarted": True,
            "how": "stopped",
            "message": "The copy service on the PC was stuck, so it was stopped. It starts again on its "
            "own within a minute.",
        }

    # ---- optional local AI tools ------------------------------------------
    # Ollama chats don't take the GPU slot: a reply would wait behind an hour-long render, and Ollama
    # fits (or partly offloads) models to the VRAM that is free by itself.
    @app.post("/ollama/chat", dependencies=[Depends(auth)])
    async def ollama_chat(req: OllamaChat):
        evicted = warm.touch(req.model)
        try:
            for old in evicted:
                await asyncio.to_thread(
                    _http_json, "http://127.0.0.1:11434/api/generate", {"model": old, "keep_alive": 0}, 30
                )
            return await asyncio.to_thread(
                _http_json,
                "http://127.0.0.1:11434/api/chat",
                {
                    "model": req.model,
                    "messages": req.messages,
                    "options": req.options,
                    "stream": False,
                    "keep_alive": -1,
                },
            )
        except (urllib.error.URLError, OSError) as exc:
            raise HTTPException(503, f"Ollama is not running on the PC: {exc}") from exc

    @app.post("/comfy/generate", dependencies=[Depends(auth)])
    async def comfy_generate(req: ComfyRequest):
        """Run a ComfyUI workflow while holding a GPU slot, like any other GPU job.

        The job runs in the background (it keeps its place if the client goes away), and this
        request waits for it. ``timeout`` counts from when the workflow reaches ComfyUI.
        """
        base = COMFY_URL
        try:  # before queueing, so nobody waits an hour to hear ComfyUI isn't there
            await asyncio.to_thread(_http_json, f"{base}/system_stats", None, 10)
        except (urllib.error.URLError, OSError, ValueError) as exc:
            raise HTTPException(503, f"ComfyUI is not running on the PC: {exc}") from exc
        job = queue.create("comfy", "comfy-generate", ["comfyui"], root / "workspace", gpu=True)
        problem: list[tuple[int, str]] = []

        def fail(status: int, detail: str) -> int:
            problem.append((status, detail))
            job.emit({"type": "stderr", "data": f"PC Bridge: {detail}\n"})
            return 1

        async def work(job: Job) -> int:
            try:
                sub = await asyncio.to_thread(_http_json, f"{base}/prompt", {"prompt": req.workflow}, 30)
            except urllib.error.HTTPError as exc:
                body = exc.read().decode("utf-8", "replace")[:500]
                return fail(503, f"ComfyUI refused the workflow (HTTP {exc.code}): {body}")
            except (urllib.error.URLError, OSError, ValueError) as exc:
                return fail(503, f"ComfyUI is not running on the PC: {exc}")
            pid = (sub or {}).get("prompt_id")
            if not pid:
                return fail(503, f"ComfyUI did not accept the workflow: {sub}")
            job.emit({"type": "stdout", "data": f"ComfyUI prompt {pid} queued\n"})
            deadline = time.monotonic() + req.timeout
            unanswered_since: float | None = None
            while not job._cancel:
                if time.monotonic() >= deadline:
                    await asyncio.to_thread(_comfy_stop, base, pid, COMFY_STOP_WAIT_S)
                    return fail(504, "ComfyUI did not finish in time")
                try:
                    hist = await asyncio.to_thread(_http_json, f"{base}/history/{pid}", None, 30) or {}
                except (urllib.error.URLError, OSError, ValueError) as exc:
                    # The prompt may still be running: one missed answer must not free the GPU slot.
                    now = time.monotonic()
                    unanswered_since = unanswered_since or now
                    if now - unanswered_since < COMFY_UNANSWERED_S:
                        await asyncio.sleep(COMFY_POLL_S)
                        continue
                    await asyncio.to_thread(_comfy_stop, base, pid, COMFY_STOP_WAIT_S)
                    return fail(503, f"ComfyUI stopped answering: {exc}")
                unanswered_since = None
                if pid in hist:
                    job.exited = time.time()  # saving the images below is output collection
                    error = _comfy_error(hist[pid])
                    if error:
                        job.emit({"type": "stderr", "data": f"ComfyUI: {error}\n"})
                        return 1
                    for node in hist[pid].get("outputs", {}).values():
                        for img in node.get("images", []):
                            q = urllib.parse.urlencode(img)
                            dest = job.folder / "output" / Path(img["filename"]).name
                            await asyncio.to_thread(urllib.request.urlretrieve, f"{base}/view?{q}", dest)
                            job.outputs.append(dest.relative_to(root).as_posix())
                    return 0
                await asyncio.sleep(COMFY_POLL_S)
            await asyncio.to_thread(_comfy_stop, base, pid, COMFY_STOP_WAIT_S)
            return -1

        await queue.submit(job, work)
        async for _ in job.follow():
            pass
        if problem:
            raise HTTPException(*problem[0])
        return job.summary()

    return app
