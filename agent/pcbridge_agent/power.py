# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Put the PC to sleep when PC Bridge has had nothing to do for a while (OFF unless turned on).

Every one of these must hold, checked once a minute: the setting is on; no job is running,
waiting or held for later; no job for N minutes (and not within N minutes of the helper starting
or the PC waking); nobody has used the PC's keyboard or mouse for N minutes; no keep-awake hold
(``awake_until``) is open; and the Mac has woken this PC with Wake-on-LAN at least once, so a job
sent later can wake it again. Sleep is Windows' normal sleep (SetSuspendState), never hibernate
or shut down.

Each sleep and wake-up is written to ``logs/sleep.jsonl`` (and the helper's log), which is also
where "PC slept 6 h this week" comes from: real times, no estimates.
"""

from __future__ import annotations

import json
import logging
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

log = logging.getLogger(__name__)

CHECK_S = 60.0
DEFAULT_IDLE_MINS = 30
MAX_RECORDS = 500  # sleep log lines kept
WEEK_S = 7 * 24 * 3600.0


@dataclass
class SleepInputs:
    enabled: bool
    idle_mins: float
    active_jobs: int  # running + queued + held for later
    last_activity: float  # Unix time of the last job start/end, helper start or wake-up
    input_idle_secs: float | None  # None: the PC can't tell
    awake_until: float
    wol_confirmed: bool
    now: float


def sleep_blocker(i: SleepInputs) -> str | None:
    """Why the PC must stay awake right now, or None when it may sleep."""
    window = max(1.0, i.idle_mins) * 60
    if not i.enabled:
        return "off"
    if not i.wol_confirmed:
        return "wake_unconfirmed"
    if i.active_jobs > 0:
        return "jobs"
    if i.now < i.awake_until:
        return "keep_awake"
    if i.now - i.last_activity < window:
        return "recent_job"
    if i.input_idle_secs is None or i.input_idle_secs < window:
        return "someone_using_pc"
    return None


def suspend() -> bool:
    """Windows sleep (not hibernate, not shut down). True when Windows accepted it."""
    if sys.platform != "win32":
        return False
    import ctypes

    # SetSuspendState(hibernate=False, force=False, wakeup_events_disabled=False): wake timers and
    # Wake-on-LAN keep working.
    return bool(ctypes.windll.powrprof.SetSuspendState(False, False, False))  # type: ignore[attr-defined]


def slept_secs(records: list[dict], since: float, now: float) -> float:
    """Seconds asleep between ``since`` and ``now``, from finished sleep → wake-up records."""
    total = 0.0
    for r in records:
        a, b = r.get("slept"), r.get("resumed")
        if not isinstance(a, (int, float)) or not isinstance(b, (int, float)) or b <= a:
            continue
        total += max(0.0, min(b, now) - max(a, since))
    return total


class SleepLog:
    """``logs/sleep.jsonl``: one ``{"slept": t, "resumed": t}`` line per sleep, newest last."""

    def __init__(self, path: Path):
        self.path = path

    def read(self) -> list[dict]:
        try:
            lines = self.path.read_text("utf-8").splitlines()
        except OSError:
            return []
        out = []
        for line in lines[-MAX_RECORDS:]:
            try:
                rec = json.loads(line)
            except ValueError:
                continue
            if isinstance(rec, dict):
                out.append(rec)
        return out

    def add(self, rec: dict) -> None:
        recs = [*self.read(), rec][-MAX_RECORDS:]
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text("".join(json.dumps(r) + "\n" for r in recs), "utf-8")


class WakeProof:
    """Whether the Mac has woken this PC with Wake-on-LAN (``config/power.json``)."""

    def __init__(self, path: Path):
        self.path = path

    def get(self) -> float | None:
        try:
            at = json.loads(self.path.read_text("utf-8")).get("wol_ok_at")
        except (OSError, ValueError, AttributeError):
            return None
        return float(at) if isinstance(at, (int, float)) else None

    def set(self, at: float) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text(json.dumps({"wol_ok_at": at}), "utf-8")


class IdleSleeper:
    """The once-a-minute check. Clock, input idle time and the sleep call are replaceable in tests."""

    def __init__(
        self,
        root: Path,
        enabled: bool,
        idle_mins: float,
        active_jobs: Callable[[], int],
        last_job_activity: Callable[[], float],
        awake_until: Callable[[], float],
        input_idle_secs: Callable[[], float | None],
        clock: Callable[[], float] = time.time,
        do_suspend: Callable[[], bool] = suspend,
    ):
        self.enabled = enabled
        self.idle_mins = idle_mins
        self.active_jobs = active_jobs
        self.last_job_activity = last_job_activity
        self.awake_until = awake_until
        self.input_idle_secs = input_idle_secs
        self.clock = clock
        self.do_suspend = do_suspend
        self.log = SleepLog(root / "logs" / "sleep.jsonl")
        self.proof = WakeProof(root / "config" / "power.json")
        self.wol_ok_at = self.proof.get()  # read once; /status must not touch the disk
        self.started = clock()
        self.woke_at = 0.0
        self.last_tick = self.started
        self.pending: float | None = None  # asked Windows to sleep at this time, wake-up not seen yet
        self.blocker: str | None = "off"
        self.slept_week = 0.0
        self._refresh_week()

    def _refresh_week(self) -> None:
        now = self.clock()
        self.slept_week = slept_secs(self.log.read(), now - WEEK_S, now)

    def _note_wake(self, now: float) -> None:
        """Record the sleep that started at ``pending`` as having ended at ``now``."""
        if self.pending is None:
            return
        log.info("PC woke up after sleeping %.0f min", (now - self.pending) / 60)
        self.log.add({"slept": self.pending, "resumed": now})
        self.woke_at = now
        self.pending = None
        self._refresh_week()

    def inputs(self, now: float) -> SleepInputs:
        return SleepInputs(
            enabled=self.enabled,
            idle_mins=self.idle_mins,
            active_jobs=self.active_jobs(),
            last_activity=max(self.started, self.woke_at, self.last_job_activity()),
            input_idle_secs=self.input_idle_secs(),
            awake_until=self.awake_until(),
            wol_confirmed=self.wol_ok_at is not None,
            now=now,
        )

    def tick(self) -> bool:
        """One check. Returns True when it asked Windows to sleep."""
        now = self.clock()
        if self.pending is not None:
            if now - self.last_tick > 2 * CHECK_S:
                self._note_wake(now)  # the helper was frozen while the PC slept
            elif now - self.pending > 3 * CHECK_S:
                self.pending = None  # no gap: Windows didn't really sleep
        self.last_tick = now
        if self.pending is not None:
            return False
        self.blocker = sleep_blocker(self.inputs(now))
        if self.blocker is not None:
            return False
        log.info(
            "Putting the PC to sleep: no PC Bridge jobs and nobody at the PC for %.0f minutes", self.idle_mins
        )
        self.pending = now
        if not self.do_suspend():
            log.warning("Windows didn't go to sleep (SetSuspendState refused)")
            self.pending = None
            return False
        # SetSuspendState usually returns once the PC is awake again; if it returned at once, the
        # next check sees the gap instead.
        back = self.clock()
        if back - now > 2 * CHECK_S:
            self._note_wake(back)
            self.last_tick = back
        return True

    def confirm_wake(self, at: float) -> None:
        """The Mac woke this PC with Wake-on-LAN (remembered across restarts)."""
        self.wol_ok_at = at
        self.proof.set(at)

    def status(self) -> dict:
        return {
            "sleep_when_idle": self.enabled,
            "sleep_idle_mins": self.idle_mins,
            "wol_confirmed": self.wol_ok_at is not None,
            "slept_secs_week": round(self.slept_week),
            "blocker": self.blocker if self.enabled else None,
        }
