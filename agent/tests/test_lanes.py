# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""The light lane (quick checks beside the GPU job) and the "no output for a while" fields."""

import asyncio
import shutil
import sys
import time

import pytest
from fastapi.testclient import TestClient

import pcbridge_agent.lanes as lanes
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings
from pcbridge_agent.jobs import Job, JobQueue
from pcbridge_agent.lanes import is_light

PY = sys.executable
HOSTNAME = shutil.which("hostname")  # a real light program on Windows, macOS and Linux


@pytest.mark.parametrize(
    "argv",
    [
        ["where", "ffmpeg"],
        ["C:\\Windows\\System32\\where.exe", "python"],
        ["hostname"],
        ["tasklist", "/FI", "IMAGENAME eq ffmpeg.exe"],
        ["nvidia-smi"],
        ["nvidia-smi", "--query-gpu=name,memory.used", "--format=csv,noheader"],
        ["nvidia-smi", "-L"],
        ["git", "status", "--short"],
        ["git", "-C", "workspace/proj", "log", "-1"],
        ["powershell", "-NoProfile", "-Command", "Get-Process | Sort-Object CPU | Select-Object -First 5"],
        [
            "powershell",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Get-CimInstance Win32_VideoController",
        ],
        ["powershell", "-Command", "Test-Path D:\\PCBridge\\workspace\\a.mp4"],
        ["powershell", "-Command", "where.exe python 2>$null; $env:PATH -split ';'"],
        ["powershell", "-Command", "Get-Command ffmpeg -ErrorAction SilentlyContinue"],
        ["powershell", "-Command", "[Environment]::GetEnvironmentVariable('Path','Machine')"],
        ["powershell", "-Command", "(Get-Item D:\\x.mp4).Length"],
        ["powershell", "Get-Date"],
        ["pwsh", "-c", "Get-ChildItem workspace | Format-Table Name, Length"],
        ["cmd", "/c", "dir workspace"],
        ["cmd", "/d", "/c", "where python 2>nul && echo found"],
    ],
)
def test_quick_checks_are_light(argv):
    assert is_light("run", argv)


@pytest.mark.parametrize(
    "argv",
    [
        ["ffmpeg", "-i", "a.mp4", "b.mp4"],
        ["ffmpeg", "-version"],  # even an info command: only the listed programs count
        ["blender", "-b", "scene.blend", "-a"],
        [PY, "-c", "print(1)"],
        ["python", "train.py"],
        ["docker", "ps"],
        ["npm", "run", "build"],
        ["node", "x.js"],
        ["ollama", "run", "llama3"],
        ["claude", "-p", "hi"],
        ["git", "clone", "https://example.com/r.git"],
        ["git", "pull"],
        ["nvidia-smi", "-r"],  # resets the GPU
        ["nvidia-smi", "-pl", "200"],
        ["nvidia-smi", "-l", "1"],  # repeats forever
        ["powershell", "-File", "check.ps1"],
        ["powershell", "-EncodedCommand", "ZQBjAGgAbwA="],
        ["powershell", "-Command", "ffmpeg -i a.mp4 b.mp4"],
        ["powershell", "-Command", "& 'C:\\tools\\x.exe' --go"],
        ["powershell", "-Command", "python -c 'import torch'"],
        ["powershell", "-Command", "Get-Process | Stop-Process"],
        ["powershell", "-Command", "Start-Process ffmpeg"],
        ["powershell", "-Command", "Get-Date > now.txt"],
        ["powershell", "-Command", "Get-Process | Out-File p.txt"],
        ["powershell", "-Command", "Remove-Item x"],
        ["powershell", "-Command", "Invoke-WebRequest https://x -OutFile y"],
        ["powershell", "-Command", "Get-ChildItem | ForEach-Object { Remove-Item $_ }"],
        ["powershell", "-Command", "Get-Item (Start-Process ffmpeg)"],
        ["powershell", "-Command", "[System.Diagnostics.Process]::Start('ffmpeg')"],
        ["powershell", "-Command", "[IO.File]::WriteAllText('a.txt','x')"],
        ["powershell", "-Command", "$p = Start-Process ffmpeg -PassThru"],
        ["powershell", "-Command", "Get-Date; .\\render.bat"],
        ["powershell", "-Command", "iex (Get-Content script.txt)"],
        ["powershell", "-Command", "Write-Output `ffmpeg"],
        ["powershell", "-Command", "x" * 3000],
        ["powershell", "-Command", ""],
        ["cmd", "/k", "dir"],  # stays open
        ["cmd", "/c", "copy a.mp4 b.mp4"],
        ["cmd", "/c", "render.cmd"],
        ["cmd", "/c", "echo hi > out.txt"],
        ["somethingunknown", "--status"],
    ],
)
def test_heavy_or_unknown_commands_never_go_to_the_light_lane(argv):
    assert not is_light("run", argv)


def test_only_plain_run_jobs_can_be_light():
    for kind in ("delegate", "comfy", "install"):
        assert not is_light(kind, ["hostname"])
    assert not is_light("run", [])


def _q(tmp_path, light=True) -> JobQueue:
    (tmp_path / "workspace").mkdir(exist_ok=True)
    return JobQueue(tmp_path, max_parallel=1, light_lane=light)


async def _wait(job: Job, state: str, limit: float = 10.0) -> None:
    deadline = time.monotonic() + limit
    while job.state != state:
        assert time.monotonic() < deadline, f"{job.name} stayed {job.state}"
        await asyncio.sleep(0.02)


async def _finish(*jobs: Job) -> None:
    for j in jobs:
        async for _ in j.follow():
            pass


@pytest.mark.skipif(HOSTNAME is None, reason="needs the hostname program")
def test_light_job_runs_while_a_long_gpu_job_holds_the_slot(tmp_path):
    async def main():
        q = _q(tmp_path)
        cwd = tmp_path / "workspace"
        gpu = q.create("run", "render", [PY, "-c", "import time; time.sleep(30)"], cwd)
        await q.submit(gpu)
        await _wait(gpu, "running")
        quick = q.create("run", "check", [HOSTNAME], cwd)
        await q.submit(quick)
        await asyncio.wait_for(_finish(quick), 10)
        assert quick.state == "done" and quick.exit_code == 0
        assert gpu.state == "running"  # still holding the GPU slot
        assert quick.light and not gpu.light
        assert quick.summary()["lane"] == "light" and gpu.summary()["lane"] == "gpu"
        assert quick.queue_secs() < 2 and quick.duration() is not None and quick.duration() < 5
        assert quick.outputs == []  # light jobs don't collect (or claim) files
        assert q.queue_depth() == 1  # only the GPU job counts for the Mac's routing
        await q.cancel(gpu.id)
        await _finish(gpu)
        assert gpu.state == "cancelled"

    asyncio.run(main())


def test_gpu_jobs_still_wait_for_the_gpu_slot(tmp_path):
    async def main():
        q = _q(tmp_path)
        cwd = tmp_path / "workspace"
        a = q.create("run", "a", [PY, "-c", "import time; time.sleep(0.4)"], cwd)
        b = q.create("run", "b", [PY, "-c", "import time; time.sleep(0.2)"], cwd)
        heavy_shell = q.create("run", "c", ["powershell", "-Command", "ffmpeg -i a.mp4 b.mp4"], cwd)
        for j in (a, b, heavy_shell):
            await q.submit(j)
        await _wait(a, "running")
        assert not any(j.light for j in (a, b, heavy_shell))
        assert q.position(b.id) == 1 and q.position(heavy_shell.id) == 2
        await _finish(a, b, heavy_shell)
        assert b.started >= a.finished and heavy_shell.started >= b.finished  # one at a time, in order
        assert b.queue_secs() == pytest.approx(b.acquired - b.queued, abs=0.01)
        assert b.queue_secs() >= 0.3  # waited for a
        assert 0.15 <= b.duration() < 3

    asyncio.run(main())


@pytest.mark.skipif(HOSTNAME is None, reason="needs the hostname program")
def test_light_lane_off_keeps_the_old_queue(tmp_path):
    async def main():
        q = _q(tmp_path, light=False)
        cwd = tmp_path / "workspace"
        gpu = q.create("run", "render", [PY, "-c", "import time; time.sleep(0.5)"], cwd)
        quick = q.create("run", "check", [HOSTNAME], cwd)
        await q.submit(gpu)
        await q.submit(quick)
        await _finish(gpu, quick)
        assert not quick.light and quick.summary()["lane"] == "gpu"
        assert quick.started >= gpu.finished

    asyncio.run(main())


def test_cancel_works_in_both_lanes_and_times_stay_right(tmp_path, monkeypatch):
    # Python stands in for a light program here, so the light job can be long and cancelled.
    monkeypatch.setattr(lanes, "is_light", lambda kind, argv: "LIGHT" in argv[-1])

    async def main():
        q = _q(tmp_path)
        cwd = tmp_path / "workspace"
        gpu = q.create("run", "render", [PY, "-c", "import time; time.sleep(30)"], cwd)
        hung = q.create("run", "hung", [PY, "-c", "import time; time.sleep(30)  # LIGHT"], cwd)
        behind = q.create("run", "behind", [PY, "-c", "print(1)  # LIGHT"], cwd)
        gpu2 = q.create("run", "render2", [PY, "-c", "print(2)"], cwd)
        for j in (gpu, hung, behind, gpu2):
            await q.submit(j)
        await _wait(gpu, "running")
        await _wait(hung, "running")
        assert hung.light and behind.light and not gpu2.light
        assert behind.state == "queued" and q.position(behind.id) == 1  # one light slot
        assert gpu2.state == "queued" and q.position(gpu2.id) == 1
        await asyncio.sleep(0.4)
        # Cancel the waiting light job, then the stuck one: the GPU job keeps running.
        assert await q.cancel(behind.id)
        await _finish(behind)
        assert behind.state == "cancelled" and behind.started is None
        assert await q.cancel(hung.id)
        await _finish(hung)
        assert hung.state == "cancelled" and gpu.state == "running"
        assert 0.3 <= hung.duration() < 10 and hung.queue_secs() < 1
        assert await q.cancel(gpu.id)
        await _finish(gpu, gpu2)
        assert gpu.state == "cancelled" and gpu2.state == "done"
        assert gpu2.queue_secs() >= 0.4 and gpu2.started >= gpu.finished
        assert not q.running and not q.waiting

    asyncio.run(main())


def test_quiet_secs_counts_from_the_last_output(tmp_path):
    async def main():
        q = _q(tmp_path, light=False)
        cwd = tmp_path / "workspace"
        code = "import sys, time; print('hi'); sys.stdout.flush(); time.sleep(30)"
        j = q.create("run", "quiet", [PY, "-c", code], cwd)
        assert j.summary()["quiet_secs"] is None  # not running yet
        await q.submit(j)
        deadline = time.monotonic() + 10
        while not j.summary()["last_output"]:
            assert time.monotonic() < deadline
            await asyncio.sleep(0.02)
        await asyncio.sleep(0.5)
        s = j.summary()
        assert s["quiet_secs"] >= 0.4
        assert s["quiet_secs"] == pytest.approx(time.time() - s["last_output"], abs=0.2)
        await q.cancel(j.id)
        await _finish(j)
        assert j.summary()["quiet_secs"] is None and j.summary()["last_output"]

    asyncio.run(main())


def test_quiet_secs_counts_from_the_start_before_any_output(tmp_path):
    async def main():
        q = _q(tmp_path, light=False)
        j = q.create("run", "silent", [PY, "-c", "import time; time.sleep(30)"], tmp_path / "workspace")
        await q.submit(j)
        await _wait(j, "running")
        while j._proc is None:
            await asyncio.sleep(0.02)
        await asyncio.sleep(0.4)
        s = j.summary()
        assert s["last_output"] is None and s["quiet_secs"] >= 0.3
        await q.cancel(j.id)
        await _finish(j)

    asyncio.run(main())


def test_status_reports_the_light_lane_setting(tmp_path):
    s = Settings.load(tmp_path / "PCBridge")
    assert s.light_lane is True  # on by default
    app = create_app(s)
    client = TestClient(app)
    r = client.post("/pair", json={"code": app.state.pairing.ensure_code(), "device_name": "m"})
    client.headers["Authorization"] = f"Bearer {r.json()['token']}"
    body = client.get("/status").json()
    assert body["light_lane"] is True and app.state.queue.light_lane is True

    (s.root_path / "config" / "settings.json").write_text('{"light_lane": false}', "utf-8")
    off = create_app(Settings.load(tmp_path / "PCBridge"))
    assert off.state.queue.light_lane is False
