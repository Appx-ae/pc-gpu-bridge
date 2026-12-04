# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Sleep when idle: every blocking condition, with the clock, input time and sleep call faked.
Nothing here calls the real SetSuspendState."""

import dataclasses

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent import power
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings

NOW = 1_800_000_000.0
MIN = 60.0


def ok_inputs(**kw) -> power.SleepInputs:
    base = power.SleepInputs(
        enabled=True,
        idle_mins=30,
        active_jobs=0,
        last_activity=NOW - 31 * MIN,
        input_idle_secs=31 * MIN,
        awake_until=0.0,
        wol_confirmed=True,
        now=NOW,
    )
    return dataclasses.replace(base, **kw)


def test_sleeps_when_every_condition_holds():
    assert power.sleep_blocker(ok_inputs()) is None


@pytest.mark.parametrize(
    "change,why",
    [
        ({"enabled": False}, "off"),
        ({"wol_confirmed": False}, "wake_unconfirmed"),
        ({"active_jobs": 1}, "jobs"),  # running, queued or held for later
        ({"awake_until": NOW + 60}, "keep_awake"),
        ({"last_activity": NOW - 29 * MIN}, "recent_job"),
        ({"input_idle_secs": 5 * MIN}, "someone_using_pc"),
        ({"input_idle_secs": None}, "someone_using_pc"),  # can't tell: stay awake
    ],
)
def test_each_condition_blocks_sleep(change, why):
    assert power.sleep_blocker(ok_inputs(**change)) == why


def test_idle_minutes_setting_is_used():
    i = ok_inputs(idle_mins=60, last_activity=NOW - 45 * MIN, input_idle_secs=45 * MIN)
    assert power.sleep_blocker(i) == "recent_job"
    assert power.sleep_blocker(dataclasses.replace(i, idle_mins=40)) is None


def test_slept_secs_counts_only_the_window():
    recs = [
        {"slept": NOW - 10 * 86400, "resumed": NOW - 10 * 86400 + 3600},  # too old
        {"slept": NOW - 7 * 86400 - 1800, "resumed": NOW - 7 * 86400 + 1800},  # half inside
        {"slept": NOW - 7200, "resumed": NOW - 3600},
        {"slept": NOW - 100},  # not woken yet: not counted
        {"slept": "x", "resumed": 3},
    ]
    assert power.slept_secs(recs, NOW - power.WEEK_S, NOW) == 1800 + 3600


class Fake:
    def __init__(self, tmp_path, **kw):
        self.now = NOW
        self.jobs = 0
        self.last_job = NOW - 3600
        self.idle = 3600.0
        self.awake_until = 0.0
        self.suspends = 0
        self.suspend_ok = True
        self.sleep_for = 0.0  # how long the fake "sleep" lasts before SetSuspendState returns
        self.s = power.IdleSleeper(
            tmp_path,
            kw.get("enabled", True),
            30,
            active_jobs=lambda: self.jobs,
            last_job_activity=lambda: self.last_job,
            awake_until=lambda: self.awake_until,
            input_idle_secs=lambda: self.idle,
            clock=lambda: self.now,
            do_suspend=self.suspend,
        )
        self.s.started = NOW - 3600

    def suspend(self):
        self.suspends += 1
        self.now += self.sleep_for
        return self.suspend_ok


def test_needs_a_wake_from_the_mac_first(tmp_path):
    f = Fake(tmp_path)
    assert not f.s.tick() and f.s.blocker == "wake_unconfirmed" and f.suspends == 0
    f.s.confirm_wake(NOW)
    assert (
        power.IdleSleeper(tmp_path, True, 30, lambda: 0, lambda: 0, lambda: 0, lambda: None).wol_ok_at == NOW
    )
    assert f.s.tick() and f.suspends == 1


def test_off_by_default_never_sleeps(tmp_path):
    f = Fake(tmp_path, enabled=False)
    f.s.confirm_wake(NOW)
    assert not f.s.tick() and f.suspends == 0
    assert Settings.load(tmp_path / "PCBridge").sleep_when_idle is False


def test_sleep_and_wake_are_logged_and_counted(tmp_path):
    f = Fake(tmp_path)
    f.s.confirm_wake(NOW)
    f.sleep_for = 6 * 3600  # SetSuspendState returns when the PC wakes
    assert f.s.tick()
    recs = f.s.log.read()
    assert recs == [{"slept": NOW, "resumed": NOW + 6 * 3600}]
    assert f.s.status()["slept_secs_week"] == 6 * 3600
    # Just woke up: it doesn't go straight back to sleep.
    f.now += MIN
    assert not f.s.tick() and f.s.blocker == "recent_job"


def test_wake_seen_from_the_gap_when_suspend_returns_at_once(tmp_path):
    f = Fake(tmp_path)
    f.s.confirm_wake(NOW)
    assert f.s.tick() and f.s.pending == NOW
    f.now += 2 * 3600  # the helper was frozen while the PC slept
    assert not f.s.tick()
    assert f.s.log.read() == [{"slept": NOW, "resumed": NOW + 2 * 3600}]
    assert f.suspends == 1


def test_refused_sleep_is_not_logged(tmp_path):
    f = Fake(tmp_path)
    f.s.confirm_wake(NOW)
    f.suspend_ok = False
    assert not f.s.tick() and f.s.pending is None and f.s.log.read() == []


def test_status_reports_power_and_mac_can_confirm_wake(tmp_path):
    s = Settings.load(tmp_path / "PCBridge")
    app = create_app(s)
    c = TestClient(app)
    c.headers["Authorization"] = (
        "Bearer " + c.post("/pair", json={"code": app.state.pairing.ensure_code()}).json()["token"]
    )
    p = c.get("/status").json()["power"]
    assert p == {
        "sleep_when_idle": False,
        "sleep_idle_mins": 30,
        "wol_confirmed": False,
        "slept_secs_week": 0,
        "blocker": None,
    }
    assert TestClient(app).post("/power/woken").status_code == 401
    assert c.post("/power/woken").json()["ok"]
    assert c.get("/status").json()["power"]["wol_confirmed"] is True
