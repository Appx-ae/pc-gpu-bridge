# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""The copy service (Syncthing) health check and restart endpoints, with Syncthing faked."""

import socket
import urllib.error

import pytest
from test_api import env  # noqa: F401  (the paired-client fixture)

import pcbridge_agent.app as app_mod
from pcbridge_agent import syncthing as st_mod
from pcbridge_agent.syncthing import Syncthing, listener_pid


class Resp:
    def __init__(self, body=b""):
        self.body = body

    def read(self):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def fake_syncthing(monkeypatch, opener):
    """Every Syncthing the helper makes talks to `opener` instead of the network."""
    monkeypatch.setattr(app_mod, "Syncthing", lambda key, url: Syncthing(key, url, opener=opener))


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


@pytest.fixture()
def configured(env):  # noqa: F811
    env["settings"].syncthing_api_key = "k"
    return env


def test_health_not_set_up(env):  # noqa: F811
    assert env["client"].get("/sync/health").json() == {"state": "not_set_up"}


def test_health_needs_pairing(env):  # noqa: F811
    from fastapi.testclient import TestClient

    assert TestClient(env["app"]).get("/sync/health").status_code == 401
    assert TestClient(env["app"]).post("/sync/restart").status_code == 401


def test_health_answered(configured, monkeypatch):
    seen = []

    def opener(req, timeout=10):
        seen.append((req.full_url, timeout))
        return Resp(b'{"ping": "pong"}')

    fake_syncthing(monkeypatch, opener)
    r = configured["client"].get("/sync/health").json()
    assert r["state"] == "answered" and 0 <= r["secs"] < 5
    assert seen == [("http://127.0.0.1:8385/rest/system/ping", app_mod.SYNC_PING_TIMEOUT_S)]


def test_health_failed_when_it_times_out(configured, monkeypatch):
    def opener(req, timeout=10):
        raise urllib.error.URLError(TimeoutError("timed out"))

    fake_syncthing(monkeypatch, opener)
    r = configured["client"].get("/sync/health").json()
    assert r["state"] == "failed" and "isn't responding" in r["error"]


def test_health_not_running_when_nothing_listens(configured):
    # A real refused connection: nothing listens on this port.
    configured["settings"].syncthing_url = f"http://127.0.0.1:{free_port()}"
    assert configured["client"].get("/sync/health").json() == {"state": "not_running"}


def test_restart_asks_syncthing_first(configured, monkeypatch):
    seen = []

    def opener(req, timeout=10):
        seen.append((req.get_method(), req.full_url))
        return Resp(b"")

    fake_syncthing(monkeypatch, opener)
    monkeypatch.setattr(
        st_mod, "stop_listener", lambda port: pytest.fail("must not stop an answering Syncthing")
    )
    r = configured["client"].post("/sync/restart").json()
    assert r["restarted"] and r["how"] == "asked"
    assert seen == [("POST", "http://127.0.0.1:8385/rest/system/restart")]


def test_restart_stops_a_stuck_syncthing(configured, monkeypatch):
    def opener(req, timeout=10):
        raise urllib.error.URLError(TimeoutError("timed out"))

    stopped = []
    fake_syncthing(monkeypatch, opener)
    monkeypatch.setattr(st_mod, "stop_listener", lambda port: stopped.append(port) or 4242)
    r = configured["client"].post("/sync/restart").json()
    assert r["restarted"] and r["how"] == "stopped"
    assert stopped == [8385]


def test_restart_with_nothing_running_says_so(configured, monkeypatch):
    configured["settings"].syncthing_url = f"http://127.0.0.1:{free_port()}"
    monkeypatch.setattr(st_mod, "stop_listener", lambda port: None)
    r = configured["client"].post("/sync/restart")
    assert r.status_code == 503 and "isn't running" in r.json()["detail"]


def test_restart_not_set_up(env):  # noqa: F811
    assert env["client"].post("/sync/restart").status_code == 503


def test_listener_pid_from_netstat():
    out = """
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1100
  TCP    127.0.0.1:8384         0.0.0.0:0              LISTENING       77
  TCP    127.0.0.1:8385         127.0.0.1:50211        ESTABLISHED     900
  TCP    127.0.0.1:8385         0.0.0.0:0              ABHÖREN         5120
"""
    assert listener_pid(out, 8385) == 5120
    assert listener_pid(out, 8765) is None
    assert listener_pid("", 8385) is None


def test_stop_listener_does_nothing_off_windows(monkeypatch):
    monkeypatch.setattr(st_mod.sys, "platform", "darwin")
    monkeypatch.setattr(st_mod, "_run", lambda argv: pytest.fail("must not run anything"))
    assert st_mod.stop_listener(8385) is None


def test_stop_listener_only_stops_syncthing(monkeypatch):
    netstat = "  TCP    127.0.0.1:8385         0.0.0.0:0              LISTENING       5120\n"
    ran = []

    def run(argv):
        ran.append(argv[0])
        if argv[0] == "netstat":
            return netstat
        if argv[0] == "tasklist":
            return name
        return ""

    monkeypatch.setattr(st_mod.sys, "platform", "win32")
    monkeypatch.setattr(st_mod, "_run", run)
    name = '"python.exe","5120","Console","1","20,000 K"'
    assert st_mod.stop_listener(8385) is None
    assert "taskkill" not in ran
    name = '"syncthing.exe","5120","Console","1","90,000 K"'
    assert st_mod.stop_listener(8385) == 5120
    assert ran[-1] == "taskkill"
