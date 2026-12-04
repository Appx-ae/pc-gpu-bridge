# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""PC disk space and cleanup: sizes add up, and cleanup only ever deletes PC Bridge's own old files."""

import datetime as dt
import json
import os
import time
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent import disk
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings

DAY = 86400.0
NOW = time.time()


def _file(path: Path, size: int, age_days: float = 0.0) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x" * size)
    t = NOW - age_days * DAY
    os.utime(path, (t, t))
    return path


def _job(
    root: Path, name: str, age_days: float, size: int, state: str = "done", outputs=None, day="2026-11-01"
) -> Path:
    folder = root / "jobs" / day / name
    _file(folder / "output" / "a.mp4", size)
    meta = {"id": name, "state": state, "created": NOW - age_days * DAY, "finished": NOW - age_days * DAY}
    meta["outputs"] = outputs or []
    (folder / "job.json").write_text(json.dumps(meta))
    return folder


def _cache(root: Path, name: str, age_days: float, size: int) -> Path:
    entry = root / "cache" / name
    _file(entry / "files" / "x.bin", size)
    (entry / "manifest.json").write_text(json.dumps({"outputs": [], "last_used": NOW - age_days * DAY}))
    return entry


def _link(target: Path, link: Path) -> bool:
    try:
        link.symlink_to(target, target_is_directory=target.is_dir())
        return True
    except (OSError, NotImplementedError):
        return False  # Windows without the right to make links


@pytest.fixture()
def tree(tmp_path):
    root = tmp_path / "PCBridge"
    outside = tmp_path / "Outside"
    _file(outside / "precious.txt", 1000)
    r = {
        "root": root,
        "outside": outside,
        "old_job": _job(root, "old_render", 10, 5000, outputs=["workspace/proj/a.mp4"]),
        "recent_job": _job(root, "new_render", 1, 7000, day="2026-12-03"),
        "failed_old": _job(root, "old_fail", 20, 300, state="failed"),
        "running_old": _job(root, "still_running", 30, 400, state="running"),
        "comfy_unpulled": _job(root, "comfy", 12, 600, outputs=["jobs/2026-11-01/comfy/output/img.png"]),
        "comfy_pulled": _job(root, "comfy2", 12, 800, outputs=["jobs/2026-11-01/comfy2/output/img.png"]),
        "old_cache": _cache(root, "aaa", 9, 2000),
        "new_cache": _cache(root, "bbb", 2, 3000),
        "old_worker": root / "worker" / "w1",
        "new_worker": root / "worker" / "w2",
        "shared": _file(root / "workspace" / "proj" / "a.mp4", 9000, age_days=100),
        "config": _file(root / "config" / "settings.json", 50, age_days=100),
        "models": _file(root / "models" / "big.safetensors", 4000, age_days=100),
    }
    (r["comfy_pulled"] / disk.PULLED_MARK).touch()
    _file(r["old_worker"] / "scratch.txt", 100)
    _file(r["new_worker"] / "scratch.txt", 200)
    os.utime(r["old_worker"], (NOW - 10 * DAY, NOW - 10 * DAY))
    return r


def test_sizes_add_up_and_only_old_own_files_are_reclaimable(tree):
    p = disk.plan(tree["root"], 7, now=NOW)
    got = {(i.kind, i.path.name) for i in p.items}
    assert got == {
        ("job", "old_render"),
        ("job", "old_fail"),
        ("job", "comfy2"),  # its own outputs were fetched by the Mac
        ("cache", "aaa"),
        ("worker", "w1"),
    }
    s = p.summary()
    r = s["reclaim"]
    assert r["older_than_days"] == 7
    assert r["jobs_count"] == 3 and r["jobs_bytes"] == sum(
        disk.tree_size(tree[k]) for k in ("old_job", "failed_old", "comfy_pulled")
    )
    assert r["cache_bytes"] == disk.tree_size(tree["old_cache"])
    assert r["worker_bytes"] == 100
    assert r["total_bytes"] == r["jobs_bytes"] + r["cache_bytes"] + r["worker_bytes"]
    assert s["jobs_bytes"] == disk.tree_size(tree["root"] / "jobs")
    assert s["cache_bytes"] == disk.tree_size(tree["root"] / "cache")
    assert s["worker_bytes"] == 300
    assert s["own_bytes"] == s["jobs_bytes"] + s["cache_bytes"] + s["worker_bytes"]


def test_cleanup_deletes_exactly_the_plan_and_nothing_else(tree):
    planned = disk.plan(tree["root"], 7, now=NOW).total()
    result = disk.cleanup(tree["root"], 7, now=NOW)
    assert result == {"freed_bytes": planned, "removed": 5, "failed": 0}
    for gone in ("old_job", "failed_old", "comfy_pulled", "old_cache", "old_worker"):
        assert not tree[gone].exists(), gone
    for kept in (
        "recent_job",
        "running_old",
        "comfy_unpulled",
        "new_cache",
        "new_worker",
        "shared",
        "config",
        "models",
    ):
        assert tree[kept].exists(), kept
    assert (tree["outside"] / "precious.txt").read_bytes() == b"x" * 1000
    # Nothing left to do the second time.
    assert disk.cleanup(tree["root"], 7, now=NOW) == {"freed_bytes": 0, "removed": 0, "failed": 0}


def test_jobs_still_in_the_queue_are_kept(tree):
    result = disk.cleanup(tree["root"], 7, keep=[tree["old_job"], tree["old_worker"]], now=NOW)
    assert tree["old_job"].exists() and tree["old_worker"].exists()
    assert result["removed"] == 3


def test_more_days_keeps_more(tree):
    names = {i.path.name for i in disk.plan(tree["root"], 15, now=NOW).items}
    assert names == {"old_fail"}  # only the 20-day-old job


def test_links_are_never_followed(tree):
    root, outside = tree["root"], tree["outside"]
    # A link inside an old job folder pointing outside the root: the link goes, the target stays.
    if not _link(outside, tree["old_job"] / "escape"):
        pytest.skip("can't make links here")
    # A whole "job" that is really a link to a folder outside, and a day folder that is a link.
    _file(outside / "fake_job" / "job.json", 10)
    (outside / "fake_job" / "job.json").write_text(json.dumps({"state": "done", "finished": NOW - 100 * DAY}))
    _link(outside / "fake_job", root / "jobs" / "2026-11-01" / "linked_job")
    _file(outside / "day" / "j" / "x", 10, age_days=100)
    _link(outside / "day", root / "jobs" / "2026-10-01")
    # The cache folder itself replaced by a link to outside.
    _file(outside / "cache_target" / "e" / "manifest.json", 10, age_days=100)
    _link(outside / "cache_target" / "e", root / "cache" / "linked_entry")
    size_before = disk.tree_size(tree["old_job"])
    p = disk.plan(root, 7, now=NOW)
    assert all("linked" not in i.path.name and i.path.parent.name != "2026-10-01" for i in p.items)
    assert disk.tree_size(tree["old_job"]) == size_before  # the link adds nothing
    disk.cleanup(root, 7, now=NOW)
    assert not tree["old_job"].exists()
    assert (outside / "precious.txt").exists()
    assert (outside / "fake_job" / "job.json").exists()
    assert (outside / "day" / "j" / "x").exists()
    assert (outside / "cache_target" / "e" / "manifest.json").exists()


def test_a_linked_jobs_folder_is_skipped_entirely(tmp_path):
    root = tmp_path / "PCBridge"
    root.mkdir()
    elsewhere = tmp_path / "Elsewhere"
    _job(elsewhere, "j", 30, 100)
    if not _link(elsewhere / "jobs", root / "jobs"):
        pytest.skip("can't make links here")
    assert disk.plan(root, 7, now=NOW).items == []
    disk.cleanup(root, 7, now=NOW)
    assert (elsewhere / "jobs" / "2026-11-01" / "j" / "job.json").exists()


def test_mark_pulled_only_marks_job_folders(tmp_path):
    root = tmp_path
    out = _file(root / "jobs" / "2026-11-01" / "abc_x" / "output" / "img.png", 10)
    disk.mark_pulled(root, out)
    assert (root / "jobs" / "2026-11-01" / "abc_x" / disk.PULLED_MARK).exists()
    shared = _file(root / "workspace" / "a.png", 10)
    disk.mark_pulled(root, shared)
    assert not (root / "workspace" / disk.PULLED_MARK).exists()


def test_drive_usage_and_report(tree):
    rep = disk.disk_report(tree["root"])
    d = rep["root_drive"]
    assert d["total_bytes"] > 0 and 0 <= d["free_bytes"] <= d["total_bytes"]
    assert "reclaim" in rep and rep["own_bytes"] > 0


def test_api_status_and_cleanup(tmp_path):
    s = Settings.load(tmp_path / "PCBridge")
    root = s.root_path
    # Dated today: the helper's own daily clean-up (by folder date) must not get there first.
    old = _job(root, "old", 30, 1234, day=dt.date.today().isoformat())
    _file(root / "workspace" / "keep.txt", 10, age_days=100)
    app = create_app(s)
    c = TestClient(app)
    code = app.state.pairing.ensure_code()
    c.headers["Authorization"] = "Bearer " + c.post("/pair", json={"code": code}).json()["token"]
    with c:
        deadline = time.monotonic() + 10
        while not c.get("/status").json().get("disk"):  # measured in the background after start
            assert time.monotonic() < deadline
            time.sleep(0.05)
        st = c.get("/status").json()["disk"]
        assert st["root_drive"]["total_bytes"] > 0
        assert st["reclaim"]["jobs_count"] == 1 and st["reclaim"]["total_bytes"] >= 1234
        assert c.post("/cleanup", json={"older_than_days": 0}).status_code == 422
        r = c.post("/cleanup", json={"older_than_days": 7}).json()
        assert r["ok"] and r["removed"] == 1 and r["freed_bytes"] >= 1234
        assert not old.exists() and (root / "workspace" / "keep.txt").exists()
        assert c.get("/status").json()["disk"]["reclaim"]["total_bytes"] == 0
