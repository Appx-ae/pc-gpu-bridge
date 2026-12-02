# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Ollama pass-through used by the Mac's local AI address (TidyDrop and other Ollama apps)."""

import io
import json
import urllib.error

import pytest
from fastapi.testclient import TestClient

from pcbridge_agent import app as appmod
from pcbridge_agent.app import create_app
from pcbridge_agent.config import Settings


class FakeOllama:
    """Stands in for Ollama on the PC (patched over ``_http_json``)."""

    def __init__(self, fail: Exception | None = None):
        self.calls: list[tuple[str, dict | None]] = []
        self.fail = fail

    def __call__(self, url, body=None, timeout=600):
        self.calls.append((url, body))
        if self.fail:
            raise self.fail
        if url.endswith("/api/tags"):
            return {"models": [{"name": "gemma3:12b"}]}
        if url.endswith("/api/show"):
            return {"capabilities": ["completion", "vision"]}
        return {
            "model": body["model"],
            "response": json.dumps({"title": "Dubai Electricity Bill"}),
            "done": True,
        }


@pytest.fixture()
def env(tmp_path, monkeypatch):
    fake = FakeOllama()
    monkeypatch.setattr(appmod, "_http_json", fake)
    app = create_app(Settings.load(tmp_path / "PCBridge"))
    client = TestClient(app)
    code = app.state.pairing.ensure_code()
    token = client.post("/pair", json={"code": code, "device_name": "test-mac"}).json()["token"]
    client.headers["Authorization"] = f"Bearer {token}"
    return {"client": client, "app": app, "fake": fake}


def test_generate_passes_pictures_and_format(env):
    schema = {"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]}
    r = env["client"].post(
        "/ollama/generate",
        json={
            "model": "gemma3:12b",
            "prompt": "Name this file",
            "images": ["aGVsbG8="],
            "format": schema,
            "options": {"temperature": 0.2, "num_ctx": 4096},
        },
    )
    assert r.status_code == 200, r.text
    assert json.loads(r.json()["response"]) == {"title": "Dubai Electricity Bill"}
    url, body = env["fake"].calls[-1]
    assert url == "http://127.0.0.1:11434/api/generate"
    assert body == {
        "model": "gemma3:12b",
        "prompt": "Name this file",
        "images": ["aGVsbG8="],
        "format": schema,
        "options": {"temperature": 0.2, "num_ctx": 4096},
        "stream": False,
        "keep_alive": -1,
    }


def test_generate_plain_prompt_sends_no_extras(env):
    env["client"].post("/ollama/generate", json={"model": "llama3.2", "prompt": "hi"})
    body = env["fake"].calls[-1][1]
    assert "images" not in body and "format" not in body and "system" not in body


def test_tags_and_show(env):
    assert env["client"].get("/ollama/tags").json() == {"models": [{"name": "gemma3:12b"}]}
    assert "vision" in env["client"].post("/ollama/show", json={"model": "gemma3:12b"}).json()["capabilities"]


def test_needs_pairing(env):
    anon = TestClient(env["app"])
    assert anon.get("/ollama/tags").status_code == 401
    assert anon.post("/ollama/generate", json={"model": "x", "prompt": "y"}).status_code == 401
    assert anon.post("/ollama/show", json={"model": "x"}).status_code == 401


def test_ollama_not_running_is_503(env):
    env["fake"].fail = urllib.error.URLError("connection refused")
    for r in (
        env["client"].get("/ollama/tags"),
        env["client"].post("/ollama/generate", json={"model": "x", "prompt": "y"}),
        env["client"].post("/ollama/show", json={"model": "x"}),
    ):
        assert r.status_code == 503 and "Ollama is not running" in r.json()["detail"]


def test_missing_model_says_so(env):
    env["fake"].fail = urllib.error.HTTPError(
        "http://127.0.0.1:11434/api/generate",
        404,
        "Not Found",
        {},
        io.BytesIO(b'{"error": "model \\"nope\\" not found, try pulling it first"}'),
    )
    r = env["client"].post("/ollama/generate", json={"model": "nope", "prompt": "y"})
    assert r.status_code == 404 and "not found" in r.json()["detail"]


def test_generate_keeps_models_warm_like_chats(env):
    for model in ("a", "b", "c", "d"):
        assert env["client"].post("/ollama/generate", json={"model": model, "prompt": "x"}).status_code == 200
    unloads = [b for u, b in env["fake"].calls if b and b.get("keep_alive") == 0]
    generated = [b["model"] for u, b in env["fake"].calls if b and b.get("prompt") == "x"]
    assert generated == ["a", "b", "c", "d"]
    assert all(u.endswith("/api/generate") for u, b in env["fake"].calls if b and b.get("keep_alive") == 0)
    assert len(unloads) <= 3  # evictions only, never more than one per new model
