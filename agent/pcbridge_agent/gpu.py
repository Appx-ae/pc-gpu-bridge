# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""GPU detection through ``nvidia-smi``."""

from __future__ import annotations

import math
import subprocess
from collections import deque

from .config import which

# power.draw is last so older parsers (and fake nvidia-smi scripts) that read six columns still work.
QUERY = "name,utilization.gpu,memory.used,memory.total,temperature.gpu,driver_version,power.draw"


def parse_nvidia_smi(output: str) -> list[dict]:
    """Parse ``nvidia-smi --query-gpu=... --format=csv,noheader,nounits`` output."""
    gpus = []
    for line in output.strip().splitlines():
        parts = [p.strip() for p in line.split(",")]
        if len(parts) < 6:
            continue

        def num(v: str) -> float | None:
            try:
                return float(v)
            except ValueError:
                return None

        gpus.append(
            {
                "name": parts[0],
                "utilization": num(parts[1]),
                "vram_used_mb": num(parts[2]),
                "vram_total_mb": num(parts[3]),
                "temperature_c": num(parts[4]),
                "driver": parts[5],
                "power_w": num(parts[6]) if len(parts) > 6 else None,
            }
        )
    return gpus


class GpuHistory:
    """GPU load over the last minute, one sample a second, sampled only while someone is watching."""

    WINDOW_S = 60.0
    WATCH_S = 90.0

    def __init__(self) -> None:
        self.samples: deque[tuple[float, float]] = deque()
        self.last: dict | None = None
        self.last_at = -math.inf
        self.watched_until = -math.inf
        self.cmd = ""  # the nvidia-smi command that gave `last`

    def add(self, result: dict, now: float) -> None:
        self.last, self.last_at = result, now
        g = (result.get("gpus") or [None])[0]
        if g and g.get("utilization") is not None:
            if not self.samples or now - self.samples[-1][0] >= 0.5:
                self.samples.append((now, float(g["utilization"])))
        while self.samples and now - self.samples[0][0] > self.WINDOW_S:
            self.samples.popleft()

    def values(self, now: float) -> list[float]:
        return [v for t, v in self.samples if now - t <= self.WINDOW_S]


def driver_is_recent(driver: str, minimum: float = 550.0) -> bool:
    try:
        return float(driver.split(".")[0] + "." + driver.split(".")[1]) >= minimum
    except (IndexError, ValueError):
        return False


def query_gpus(cmd: str = "nvidia-smi") -> dict:
    exe = which(cmd) or cmd
    try:
        out = subprocess.run(
            [exe, f"--query-gpu={QUERY}", "--format=csv,noheader,nounits"],
            capture_output=True,
            text=True,
            timeout=10,
        )
    except (FileNotFoundError, OSError, subprocess.TimeoutExpired) as exc:
        return {"available": False, "gpus": [], "error": f"nvidia-smi not found or failed: {exc}"}
    if out.returncode != 0:
        return {"available": False, "gpus": [], "error": out.stderr.strip() or "nvidia-smi failed"}
    gpus = parse_nvidia_smi(out.stdout)
    return {
        "available": bool(gpus),
        "gpus": gpus,
        "driver_ok": all(driver_is_recent(g["driver"]) for g in gpus) if gpus else False,
    }
