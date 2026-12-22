# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Comparing a job's folder with the Mac's: edits of the same size, and files deleted on the Mac."""

import hashlib
import os
import sys

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent import app as app_mod
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings
from pcbridge_agent.files import by_shared_folder, list_folder
from pcbridge_agent.syncthing import SyncthingError


@pytest.fixture
def pc(tmp_path):
    settings = Settings.load(tmp_path)
    app = create_app(settings)
    client = TestClient(app, headers={"Authorization": f"Bearer {app.state.pairing.local_token()}"})
    ws = settings.root_path / "workspace" / "w"
    ws.mkdir(parents=True)
    return client, ws, settings


def put(path, text, mtime=1_700_000_000.0):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    os.utime(path, (mtime, mtime))
    return path


def test_list_gives_sizes_and_times_and_leaves_out_what_the_mac_skips(pc):
    client, ws, _ = pc
    put(ws / "job" / "a.py", "12345")
    put(ws / "job" / "sub" / "b.txt", "1", 1_700_000_100.5)
    put(ws / "job" / "node_modules" / "x.js", "1")
    put(ws / "other.txt", "1")
    r = client.post("/files/list", json={"path": "workspace/w/job", "skip": ["node_modules"]}).json()
    assert sorted(r["files"]) == [["a.py", 5, 1_700_000_000.0], ["sub/b.txt", 1, 1_700_000_100.5]]
    assert r["complete"] is True and r["now"] > 1_700_000_000
    assert client.post("/files/list", json={"path": "workspace/w/none"}).json()["files"] == []
    assert client.post("/files/list", json={"path": "../.."}).status_code == 403
    assert list_folder(ws, (), limit=2)["complete"] is False


def test_verify_finds_an_edit_of_the_same_size(pc):
    client, ws, _ = pc
    same, edited = put(ws / "same.py", "X = 1"), put(ws / "edited.py", "X = 1")
    ask = [
        {
            "path": "workspace/w/same.py",
            "mtime": 1_700_000_500.25,
            "sha256": hashlib.sha256(b"X = 1").hexdigest(),
        },
        {
            "path": "workspace/w/edited.py",
            "mtime": 1_700_000_500.25,
            "sha256": hashlib.sha256(b"X = 2").hexdigest(),
        },
        {"path": "workspace/w/gone.py", "mtime": 1.0, "sha256": "0"},
    ]
    r = client.post("/files/verify", json={"files": ask}).json()
    assert r["different"] == ["workspace/w/edited.py", "workspace/w/gone.py"]
    # The same one takes the Mac's time, so it isn't read again before every job.
    assert same.stat().st_mtime == 1_700_000_500.25
    assert edited.stat().st_mtime == 1_700_000_000.0


def test_remove_only_takes_the_file_the_mac_saw_and_keeps_a_copy(pc):
    client, ws, settings = pc
    old = put(ws / "frames" / "1.png", "old")
    rewritten = put(ws / "frames" / "2.png", "new", 1_700_000_900.0)
    settings_file = settings.root_path / "config" / "auth.json"
    put(settings_file, "{}")
    seen = [
        {"path": "workspace/w/frames/1.png", "size": 3, "mtime": 1_700_000_000.0},
        {"path": "workspace/w/frames/2.png", "size": 3, "mtime": 1_700_000_000.0},
        {"path": "workspace/w/frames/3.png", "size": 3, "mtime": 1_700_000_000.0},
        {"path": "config/auth.json", "size": 2, "mtime": 1_700_000_000.0},
    ]
    assert client.post("/files/remove", json={"files": seen}).json() == {"removed": 1}
    assert not old.exists() and rewritten.exists() and settings_file.exists()
    assert (ws / ".stversions" / "frames" / "1.png").read_text() == "old"
    assert client.post("/files/remove", json={"files": [{**seen[0], "path": "../x"}]}).status_code == 403


def test_syncthing_looks_at_finished_files_but_a_busy_one_never_holds_a_job_up(pc, monkeypatch):
    client, ws, settings = pc
    settings.syncthing_api_key = "k"
    asked = []

    class Fake:
        def __init__(self, *_):
            pass

        def scan(self, folder, subs, timeout):
            asked.append((folder, subs))
            raise SyncthingError("busy")

    monkeypatch.setattr(app_mod, "Syncthing", Fake)
    code = "import os; os.makedirs('out'); open('out/a.txt', 'w').write('x')"
    r = client.post(
        "/run", json={"argv": [sys.executable, "-c", code], "cwd": "workspace/w", "stream": False}
    ).json()
    assert r["exit_code"] == 0 and r["outputs"] == ["workspace/w/out/a.txt"]
    assert asked == [("pcbridge-w", ["out"])]


def test_places_syncthing_is_asked_to_look_at(tmp_path):
    files = [tmp_path / p for p in ("w/top.txt", "w/a/1", "w/a/2", "w/a/b/3", "v/x/1")]
    assert by_shared_folder(tmp_path, [*files, tmp_path.parent / "else"]) == {
        "w": ["a", "a/b", "top.txt"],
        "v": ["x"],
    }
