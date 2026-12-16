# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""The agent becomes reachable over Tailscale whenever Tailscale connects, not only at its start."""

import asyncio
import socket

from pcbridge_agent.__main__ import TailscaleListener, _answers, serve


async def app(scope, receive, send):
    await send({"type": "http.response.start", "status": 200, "headers": []})
    await send({"type": "http.response.body", "body": b"ok"})


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


async def until(cond, secs=10.0):
    for _ in range(int(secs / 0.05)):
        if await cond():
            return True
        await asyncio.sleep(0.05)
    return False


def test_opens_once_tailscale_connects_and_then_leaves_it_alone():
    async def go():
        calls, found = [], [None]
        port = free_port()
        t = TailscaleListener(app, port, find_ip=lambda: calls.append(1) or found[0])
        await t.check()
        assert t.ip is None and not await _answers("127.0.0.1", port)
        found[0] = "127.0.0.1"  # Tailscale connects later
        await t.check()
        assert await until(lambda: _answers("127.0.0.1", port))
        asked = len(calls)
        await t.check()
        assert len(calls) == asked  # still answering: Tailscale isn't asked again
        await t.stop()

    asyncio.run(go())


def test_opens_again_after_the_address_stops_answering():
    async def go():
        port = free_port()
        t = TailscaleListener(app, port, find_ip=lambda: "127.0.0.1", every=0.1)
        run = asyncio.create_task(t.run())
        assert await until(lambda: _answers("127.0.0.1", port))
        first = t._server
        for s in first.servers:  # what a Tailscale restart does to the listening socket
            s.close()

        async def reopened():
            return t._server not in (None, first) and await _answers("127.0.0.1", port)

        assert await until(reopened)
        run.cancel()
        await t.stop()

    asyncio.run(go())


def test_an_address_that_is_not_up_yet_is_tried_again_not_fatal():
    async def go():
        t = TailscaleListener(app, free_port(), find_ip=lambda: "203.0.113.7")  # not this computer's
        await t.check()
        assert t.ip is None

    asyncio.run(go())


def test_the_pcs_own_address_answers_even_without_tailscale():
    async def go():
        port = free_port()
        t = TailscaleListener(app, port, find_ip=lambda: None, every=0.1)
        task = asyncio.create_task(serve(app, ["127.0.0.1"], port, t))
        assert await until(lambda: _answers("127.0.0.1", port))
        assert not task.done()
        task.cancel()
        await asyncio.gather(task, return_exceptions=True)

    asyncio.run(go())
