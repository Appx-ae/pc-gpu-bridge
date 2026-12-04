# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""AI models on the PC: Ollama faked, ComfyUI in a temp folder, and the delete safety rules."""

import io
import os
import sys
import urllib.error

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent import models as models_mod
from pcbridge_agent import programs
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings

GB = 1_000_000_000


class FakeOllama:
    def __init__(self, running=True):
        self.running = running
        self.tags = [
            {"name": "llama3.2:3b", "size": 2 * GB, "modified_at": "2026-11-01T10:00:00.123456789+01:00"},
            {"name": "qwen2.5:14b", "size": 9 * GB, "modified_at": "2026-10-01T10:00:00Z"},
        ]
        self.loaded = ["qwen2.5:14b"]
        self.deleted = []

    def __call__(self, path, body=None, method="GET", timeout=3):
        if not self.running:
            raise urllib.error.URLError("connection refused")
        if path == "/api/tags":
            return {"models": self.tags}
        if path == "/api/ps":
            return {"models": [{"name": n} for n in self.loaded]}
        if path == "/api/delete" and method == "DELETE":
            name = body["model"]
            if name not in [t["name"] for t in self.tags]:
                raise urllib.error.HTTPError("u", 404, "not found", {}, io.BytesIO(b""))
            self.deleted.append(name)
            self.tags = [t for t in self.tags if t["name"] != name]
            return None
        raise AssertionError(path)


def make_comfy(tmp_path):
    models = tmp_path / "ComfyUI" / "models"
    for sub in ("checkpoints", "loras", "vae", "upscale_models"):
        (models / sub).mkdir(parents=True)
    (models / "checkpoints" / "put_checkpoints_here").write_text("")
    (models / "checkpoints" / "sdxl.safetensors").write_bytes(b"x" * 3000)
    (models / "loras" / "style").mkdir()
    (models / "loras" / "style" / "ink.safetensors").write_bytes(b"x" * 200)
    (models / "vae" / "ae.pt").write_bytes(b"x" * 50)
    (models / "root-file.bin").write_bytes(b"x" * 10)  # not in a model folder: never listed
    return models


@pytest.fixture()
def env(tmp_path, monkeypatch):
    fake = FakeOllama()
    monkeypatch.setattr(models_mod, "_ollama_json", fake)
    monkeypatch.setattr(models_mod, "_comfy_folder_paths", lambda: None)
    comfy = make_comfy(tmp_path)
    s = Settings.load(tmp_path / "PCBridge")
    s.comfyui_dir = str(comfy.parent)
    app = create_app(s)
    c = TestClient(app)
    code = app.state.pairing.ensure_code()
    c.headers["Authorization"] = "Bearer " + c.post("/pair", json={"code": code}).json()["token"]
    return {"client": c, "app": app, "fake": fake, "comfy": comfy, "settings": s, "tmp": tmp_path}


def test_ollama_models_parsed_and_marked_loaded(monkeypatch):
    monkeypatch.setattr(models_mod, "_ollama_json", FakeOllama())
    r = models_mod.ollama_models()
    assert r["running"]
    assert [m["name"] for m in r["models"]] == ["qwen2.5:14b", "llama3.2:3b"]  # biggest first
    assert r["models"][0]["loaded"] and not r["models"][1]["loaded"]
    assert r["models"][1]["modified"] == pytest.approx(1793523600.123456, abs=1)


def test_ollama_not_running_is_no_models(monkeypatch):
    monkeypatch.setattr(models_mod, "_ollama_json", FakeOllama(running=False))
    assert models_mod.ollama_models() == {"running": False, "models": []}


def test_comfy_scan_groups_by_folder_and_skips_placeholders(tmp_path):
    models = make_comfy(tmp_path)
    files = models_mod.scan_comfy(models)
    assert [(f["path"], f["folder"], f["size"]) for f in files] == [
        ("checkpoints/sdxl.safetensors", "checkpoints", 3000),
        ("loras/style/ink.safetensors", "loras", 200),
        ("vae/ae.pt", "vae", 50),
    ]


@pytest.mark.skipif(sys.platform == "win32", reason="symlinks need admin rights on Windows")
def test_comfy_scan_skips_symlinks(tmp_path):
    models = make_comfy(tmp_path)
    outside = tmp_path / "secret"
    outside.mkdir()
    (outside / "big.bin").write_bytes(b"x" * 9999)
    os.symlink(outside, models / "loras" / "linked")
    os.symlink(outside / "big.bin", models / "vae" / "link.bin")
    paths = [f["path"] for f in models_mod.scan_comfy(models)]
    assert not any("linked" in p or "link.bin" in p for p in paths)


def test_find_models_dir(tmp_path, monkeypatch):
    models = make_comfy(tmp_path)
    assert models_mod.find_models_dir(str(models.parent), tmp_path) == models
    assert models_mod.find_models_dir(str(models), tmp_path) == models
    assert models_mod.find_models_dir(str(tmp_path / "nope"), tmp_path) is None
    monkeypatch.setattr(
        models_mod, "_comfy_folder_paths", lambda: {"checkpoints": [str(models / "checkpoints")]}
    )
    assert models_mod.find_models_dir("", tmp_path) == models
    monkeypatch.setattr(models_mod, "_comfy_folder_paths", lambda: None)
    monkeypatch.setattr(models_mod, "_candidates", lambda root: [tmp_path / "x" / "models", models])
    assert models_mod.find_models_dir("", tmp_path) == models


@pytest.mark.parametrize(
    "rel",
    [
        "../outside.bin",
        "loras/../../outside.bin",
        "/etc/passwd",
        "C:/Windows/notepad.exe",
        "loras\\style\\ink.safetensors",
        "root-file.bin",  # not inside a model folder
        "loras",  # a folder
        "loras/style",  # a folder
        "",
        "loras/./style/ink.safetensors",
        "loras/missing.safetensors",
    ],
)
def test_comfy_target_refuses_escapes(tmp_path, rel):
    models = make_comfy(tmp_path)
    (tmp_path / "outside.bin").write_bytes(b"x")
    listed = {f["path"] for f in models_mod.scan_comfy(models)} | {rel}
    with pytest.raises(models_mod.NotAllowed):
        models_mod.comfy_target(models, rel, listed)


def test_comfy_target_needs_the_exact_listed_path(tmp_path):
    models = make_comfy(tmp_path)
    with pytest.raises(models_mod.NotAllowed):
        models_mod.comfy_target(models, "vae/ae.pt", set())
    assert models_mod.comfy_target(models, "vae/ae.pt", {"vae/ae.pt"}) == models / "vae" / "ae.pt"


@pytest.mark.skipif(sys.platform == "win32", reason="symlinks need admin rights on Windows")
def test_comfy_target_refuses_symlinks_on_the_way(tmp_path):
    models = make_comfy(tmp_path)
    outside = tmp_path / "elsewhere"
    outside.mkdir()
    (outside / "x.bin").write_bytes(b"x")
    os.symlink(outside, models / "loras" / "linked")
    os.symlink(outside / "x.bin", models / "vae" / "x.bin")
    for rel in ("loras/linked/x.bin", "vae/x.bin"):
        with pytest.raises(models_mod.NotAllowed):
            models_mod.comfy_target(models, rel, {rel})
    assert (outside / "x.bin").exists()


def test_valid_ollama_names():
    for ok in ("llama3.2:3b", "hf.co/user/repo:Q4_K_M", "qwen2.5", "library/mistral:latest"):
        assert models_mod.valid_ollama_name(ok)
    for bad in ("", "-rf", "--insecure", "a b", "a;rm", "../x", "x" * 300):
        assert not models_mod.valid_ollama_name(bad)


def test_models_endpoint_needs_pairing_and_lists_both(env):
    assert TestClient(env["app"]).get("/models").status_code == 401
    r = env["client"].get("/models").json()
    assert r["ollama"]["running"] and len(r["ollama"]["models"]) == 2
    assert r["comfy"]["dir"] == str(env["comfy"])
    assert {f["folder"] for f in r["comfy"]["files"]} == {"checkpoints", "loras", "vae"}
    assert r["pulls"] == []


def test_models_cached_until_refresh(env):
    c, fake = env["client"], env["fake"]
    c.get("/models")
    fake.tags.append({"name": "new:1b", "size": 1, "modified_at": None})
    assert len(c.get("/models").json()["ollama"]["models"]) == 2  # cached
    assert len(c.get("/models?refresh=true").json()["ollama"]["models"]) == 3


def test_status_never_lists_models(env, monkeypatch):
    called = []
    monkeypatch.setattr(models_mod, "report", lambda *a: called.append(1) or {})
    env["client"].get("/status")
    assert not called


def test_delete_ollama_model(env):
    c, fake = env["client"], env["fake"]
    assert TestClient(env["app"]).delete("/models/ollama/llama3.2:3b").status_code == 401
    r = c.delete("/models/ollama/llama3.2:3b")
    assert r.status_code == 200, r.text
    assert fake.deleted == ["llama3.2:3b"]
    assert [m["name"] for m in c.get("/models").json()["ollama"]["models"]] == ["qwen2.5:14b"]
    assert c.delete("/models/ollama/nope:1b").status_code == 409


def test_delete_ollama_when_not_running(env):
    env["fake"].running = False
    r = env["client"].delete("/models/ollama/llama3.2:3b")
    assert r.status_code == 409 and "isn't running" in r.json()["detail"]


def test_delete_comfy_file(env):
    c, comfy = env["client"], env["comfy"]
    c.get("/models")
    assert (
        TestClient(env["app"]).request("DELETE", "/models/comfy", json={"path": "vae/ae.pt"}).status_code
        == 401
    )
    r = c.request("DELETE", "/models/comfy", json={"path": "vae/ae.pt"})
    assert r.status_code == 200, r.text
    assert r.json()["freed_bytes"] == 50 and not (comfy / "vae" / "ae.pt").exists()
    assert "vae/ae.pt" not in [f["path"] for f in c.get("/models").json()["comfy"]["files"]]


@pytest.mark.parametrize(
    "rel", ["../../PCBridge/config/settings.json", "loras", "root-file.bin", "vae/../vae/ae.pt"]
)
def test_delete_comfy_refuses_outside_paths(env, rel):
    c = env["client"]
    keep = env["tmp"] / "PCBridge" / "config" / "settings.json"
    keep.write_text("{}")
    c.get("/models")
    r = c.request("DELETE", "/models/comfy", json={"path": rel})
    assert r.status_code == 403
    assert (env["comfy"] / "root-file.bin").exists() and (env["comfy"] / "vae" / "ae.pt").exists()
    assert keep.exists()


def test_delete_comfy_without_comfyui(tmp_path, monkeypatch):
    monkeypatch.setattr(models_mod, "_ollama_json", FakeOllama())
    monkeypatch.setattr(models_mod, "_comfy_folder_paths", lambda: None)
    monkeypatch.setattr(models_mod, "_candidates", lambda root: [])
    s = Settings.load(tmp_path / "PCBridge")
    app = create_app(s)
    c = TestClient(app)
    c.headers["Authorization"] = (
        "Bearer " + c.post("/pair", json={"code": app.state.pairing.ensure_code()}).json()["token"]
    )
    assert c.get("/models").json()["comfy"] is None
    assert c.request("DELETE", "/models/comfy", json={"path": "vae/ae.pt"}).status_code == 404


def test_pull_runs_as_install_lane_job(env, monkeypatch):
    c = env["client"]
    # Python stands in for ollama.exe: the job runs whatever program the PC found.
    monkeypatch.setattr(programs, "locate", lambda cmd: sys.executable if cmd == "ollama" else None)
    q = env["app"].state.queue
    submitted = []

    async def fake_submit(job, work=None):  # the real queue is tested elsewhere; don't start a download
        submitted.append(job)
        q._enqueue(job)

    monkeypatch.setattr(q, "submit", fake_submit)
    r = c.post("/models/ollama/pull", json={"name": "llama3.2:3b"})
    assert r.status_code == 200, r.text
    job = r.json()["job"]
    assert job["lane"] == "install" and job["name"] == "download llama3.2:3b"
    assert q.jobs[job["id"]].argv[1:] == ["pull", "llama3.2:3b"] and not q.jobs[job["id"]].gpu
    assert q.lane(q.jobs[job["id"]]) == "install"
    # Clicked twice while it is still going: the same job, not a second download.
    assert c.post("/models/ollama/pull", json={"name": "llama3.2:3b"}).json()["job"]["id"] == job["id"]
    assert len(submitted) == 1
    assert c.get("/models").json()["pulls"][0]["id"] == job["id"]


def test_pull_refuses_bad_names_and_missing_ollama(env, monkeypatch):
    c = env["client"]
    assert c.post("/models/ollama/pull", json={"name": "--insecure"}).status_code == 422
    monkeypatch.setattr(programs, "locate", lambda cmd: None)
    r = c.post("/models/ollama/pull", json={"name": "llama3.2:3b"})
    assert r.status_code == 503 and "Programs" in r.json()["detail"]
