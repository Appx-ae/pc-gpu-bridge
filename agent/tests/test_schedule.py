# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Run later: jobs held until a time, or until nobody has used the PC for a while."""

import asyncio
import datetime as dt
import sys
import time

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings
from pcbridge_agent.jobs import Job, JobQueue, parse_at_local

PY = sys.executable
QUICK = [PY, "-c", "print('ok')"]


def _q(tmp_path, idle: float | None = 0.0) -> tuple[JobQueue, dict]:
    (tmp_path / "workspace").mkdir(exist_ok=True)
    q = JobQueue(tmp_path, max_parallel=1)
    q.schedule_check_s = 0.05
    fake = {"idle": idle}  # seconds since the last keyboard/mouse input, as Windows would say
    q.idle_secs = lambda: fake["idle"]
    return q, fake


async def _wait(job: Job, state: str, limit: float = 10.0) -> None:
    deadline = time.monotonic() + limit
    while job.state != state:
        assert time.monotonic() < deadline, f"{job.name} stayed {job.state}"
        await asyncio.sleep(0.02)


async def _finish(*jobs: Job) -> None:
    for j in jobs:
        async for _ in j.follow():
            pass


def test_held_until_its_time(tmp_path):
    async def main():
        q, _ = _q(tmp_path)
        job = q.create("run", "later", QUICK, tmp_path / "workspace")
        job.start_after = time.time() + 0.5
        await q.submit(job)
        s = job.summary()
        assert s["state"] == "scheduled" and s["waiting_for"] == "time"
        assert s["scheduled_for"] == job.start_after and s["queued"] is None
        assert q.queue_depth() == 0 and q.scheduled_count() == 1 and not q.waiting
        assert [e["type"] for e in job.events] == ["job", "scheduled"]
        await asyncio.sleep(0.2)
        assert job.state == "scheduled"
        await asyncio.wait_for(_finish(job), 10)
        assert job.state == "done" and job.started >= job.start_after
        assert job.queue_secs() < 1  # the hold isn't counted as waiting for the slot
        assert "queued" in [e["type"] for e in job.events]

    asyncio.run(main())


def test_held_until_the_pc_is_left_alone(tmp_path):
    async def main():
        q, fake = _q(tmp_path, idle=30.0)  # someone used the PC 30 s ago
        job = q.create("run", "away", QUICK, tmp_path / "workspace")
        job.idle_mins = 10
        await q.submit(job)
        assert job.summary()["waiting_for"] == "idle"
        await asyncio.sleep(0.3)
        assert job.state == "scheduled"
        fake["idle"] = 9 * 60.0  # still not long enough
        await asyncio.sleep(0.2)
        assert job.state == "scheduled"
        fake["idle"] = 10 * 60.0 + 1
        await asyncio.wait_for(_finish(job), 10)
        assert job.state == "done"

    asyncio.run(main())


def test_time_then_idle(tmp_path):
    async def main():
        q, fake = _q(tmp_path, idle=0.0)
        job = q.create("run", "both", QUICK, tmp_path / "workspace")
        job.start_after = time.time() + 0.3
        job.idle_mins = 5
        await q.submit(job)
        assert job.summary()["waiting_for"] == "time"
        await asyncio.sleep(0.5)
        assert job.state == "scheduled" and job.summary()["waiting_for"] == "idle"
        fake["idle"] = 3600.0
        await asyncio.wait_for(_finish(job), 10)
        assert job.state == "done"

    asyncio.run(main())


def test_unknown_idle_time_never_holds_forever(tmp_path):
    async def main():
        q, _ = _q(tmp_path, idle=None)  # not Windows: the PC can't tell
        job = q.create("run", "away", QUICK, tmp_path / "workspace")
        job.idle_mins = 10
        await q.submit(job)
        await asyncio.wait_for(_finish(job), 10)
        assert job.state == "done"

    asyncio.run(main())


def test_cancel_a_held_job(tmp_path):
    async def main():
        q, _ = _q(tmp_path)
        job = q.create("run", "later", QUICK, tmp_path / "workspace")
        job.start_after = time.time() + 3600
        await q.submit(job)
        assert await q.cancel(job.id)
        await asyncio.wait_for(_finish(job), 5)
        assert job.state == "cancelled" and job.started is None
        assert q.scheduled_count() == 0 and not q.waiting and not q.running

    asyncio.run(main())


def test_a_held_job_blocks_nothing(tmp_path):
    async def main():
        q, _ = _q(tmp_path)
        cwd = tmp_path / "workspace"
        held = q.create("run", "later", QUICK, cwd)
        held.start_after = time.time() + 3600
        await q.submit(held)
        others = [q.create("run", f"now{i}", QUICK, cwd) for i in range(2)]
        for j in others:
            await q.submit(j)
        assert q.position(others[0].id) == 1  # the held job isn't in front of it
        await asyncio.wait_for(_finish(*others), 10)
        assert all(j.state == "done" for j in others)
        assert held.state == "scheduled"
        assert q.refresh_awake()  # the PC stays awake for the held job
        await q.cancel(held.id)
        await _finish(held)

    asyncio.run(main())


def test_due_while_another_job_runs_then_waits_its_turn(tmp_path):
    async def main():
        q, _ = _q(tmp_path)
        cwd = tmp_path / "workspace"
        long = q.create("run", "long", [PY, "-c", "import time; time.sleep(1.0)"], cwd)
        await q.submit(long)
        await _wait(long, "running")
        held = q.create("run", "later", QUICK, cwd)
        held.start_after = time.time() + 0.2
        await q.submit(held)
        await _wait(held, "queued")  # its time came while the slot was busy
        assert long.state == "running" and q.position(held.id) == 1
        await asyncio.wait_for(_finish(long, held), 10)
        assert held.state == "done" and held.started >= long.finished

    asyncio.run(main())


def test_schedule_and_unschedule_a_waiting_job(tmp_path):
    async def main():
        q, _ = _q(tmp_path)
        cwd = tmp_path / "workspace"
        long = q.create("run", "long", [PY, "-c", "import time; time.sleep(0.6)"], cwd)
        a = q.create("run", "a", QUICK, cwd)
        b = q.create("run", "b", QUICK, cwd)
        for j in (long, a, b):
            await q.submit(j)
        await _wait(long, "running")
        assert await q.schedule(a.id, time.time() + 3600, None) is a
        assert a.state == "scheduled" and q.position(b.id) == 1
        assert await q.schedule(long.id, time.time() + 60, None) is None  # already started
        await asyncio.wait_for(_finish(long, b), 10)
        assert b.state == "done" and a.state == "scheduled"
        assert await q.schedule(a.id, None, None) is a  # "Cancel schedule": runs as normal
        await asyncio.wait_for(_finish(a), 10)
        assert a.state == "done"
        assert await q.schedule(a.id, time.time() + 60, None) is None  # finished

    asyncio.run(main())


def test_parse_at_local():
    now = dt.datetime(2026, 12, 4, 22, 30).timestamp()
    tonight = parse_at_local("01:00", now)
    assert dt.datetime.fromtimestamp(tonight) == dt.datetime(2026, 12, 5, 1, 0)
    assert dt.datetime.fromtimestamp(parse_at_local("23:15", now)) == dt.datetime(2026, 12, 4, 23, 15)
    assert parse_at_local("2026-12-06T03:00", now) == dt.datetime(2026, 12, 6, 3, 0).timestamp()
    assert (
        parse_at_local("2026-12-06T03:00Z", now) == dt.datetime(2026, 12, 6, 3, 0, tzinfo=dt.UTC).timestamp()
    )
    for bad in ("25:00", "tonight", ""):
        with pytest.raises(ValueError):
            parse_at_local(bad, now)


@pytest.fixture()
def client(tmp_path):
    s = Settings.load(tmp_path / "PCBridge")
    app = create_app(s)
    c = TestClient(app)
    code = app.state.pairing.ensure_code()
    token = c.post("/pair", json={"code": code, "device_name": "test-mac"}).json()["token"]
    c.headers["Authorization"] = f"Bearer {token}"
    return c, app


def test_api_run_later_and_schedule_endpoint(client):
    c, app = client
    q = app.state.queue
    with c:  # one event loop for the whole test, so a held job's task stays alive between calls
        r = c.post(
            "/run", json={"argv": QUICK, "start_after": time.time() + 0.4, "stream": False, "name": "soon"}
        )
        assert r.status_code == 200
        done = r.json()
        assert done["state"] == "done" and done["started"] >= done["scheduled_for"]

        job = q.create("run", "later", QUICK, q.root / "workspace")
        job.start_after = parse_at_local("2099-01-01T01:00")
        c.portal.call(q.submit, job)
        s = c.get(f"/jobs/{job.id}").json()
        assert s["state"] == "scheduled" and s["waiting_for"] == "time" and s["scheduled_for"] > time.time()
        assert c.get("/status").json()["scheduled"] == 1
        r = c.post(f"/jobs/{job.id}/schedule", json={"when_idle_mins": 10})
        assert (
            r.status_code == 200 and r.json()["waiting_for"] == "idle" and r.json()["scheduled_for"] is None
        )
        assert c.post(f"/jobs/{job.id}/schedule", json={"at_local": "soon"}).status_code == 422
        assert c.post(f"/jobs/{job.id}/schedule", json={"when_idle_mins": 0}).status_code == 422
        assert c.post("/jobs/nope/schedule", json={"clear": True}).status_code == 404
        assert c.post(f"/jobs/{job.id}/cancel").status_code == 200
        deadline = time.monotonic() + 5
        while c.get(f"/jobs/{job.id}").json()["state"] != "cancelled":
            assert time.monotonic() < deadline
            time.sleep(0.05)
        assert c.post(f"/jobs/{job.id}/schedule", json={"clear": True}).status_code == 409
        assert c.post("/run", json={"argv": QUICK, "at_local": "never"}).status_code == 422
