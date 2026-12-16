# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Run the agent: ``python -m pcbridge_agent [--root D:\\PCBridge] [--port 8765]``.

Listens on 127.0.0.1 (for the PC's own tray app) and on the Tailscale IP only — never on the
home Wi-Fi/LAN address — so only your own devices on your Tailscale network can reach it.
Tailscale may connect after the agent starts, or restart while it runs: see :class:`TailscaleListener`.
"""

from __future__ import annotations

import argparse
import asyncio
import logging
import os
import shutil
import socket
import subprocess
import sys
from logging.handlers import RotatingFileHandler
from pathlib import Path

import uvicorn

from .app import create_app
from .config import Settings, default_root


def tailscale_ip() -> str | None:
    candidates = [shutil.which("tailscale"), r"C:\Program Files\Tailscale\tailscale.exe"]
    for exe in filter(None, candidates):
        try:
            out = subprocess.run([exe, "ip", "-4"], capture_output=True, text=True, timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            continue
        ip = out.stdout.strip().splitlines()[0] if out.stdout.strip() else ""
        if ip.startswith("100."):
            return ip
    return None


def _server(app, host: str, port: int) -> uvicorn.Server:
    return uvicorn.Server(uvicorn.Config(app, host=host, port=port, log_level="info"))


async def _answers(ip: str, port: int) -> bool:
    """Something accepts connections on ``ip:port``."""
    try:
        _, writer = await asyncio.wait_for(asyncio.open_connection(ip, port), 3)
    except (TimeoutError, OSError):
        return False
    writer.close()
    return True


class TailscaleListener:
    """Keeps the agent reachable on this PC's Tailscale address.

    Windows often starts the agent before Tailscale is connected, and Tailscale restarts when it
    updates. Both used to leave the agent answering only on 127.0.0.1 until it was restarted: fine
    on the PC's own screen, unreachable from the Mac. So this checks the address now and then, and
    opens it (again) whenever it doesn't answer. While it answers, no program is started.
    """

    def __init__(self, app, port: int, *, find_ip=tailscale_ip, every: float = 15.0):
        self.app, self.port, self.find_ip, self.every = app, port, find_ip, every
        self.ip: str | None = None
        self._server: uvicorn.Server | None = None
        self._tasks: set[asyncio.Task] = set()
        self._warned = False

    async def check(self) -> None:
        if self.ip and await _answers(self.ip, self.port):
            return
        ip = await asyncio.to_thread(self.find_ip)
        if not ip:
            if not self._warned:
                logging.warning("Tailscale isn't connected: only reachable from this PC until it is.")
                self._warned = True
            return
        self._close()
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            # On Windows this option would let another program take over the port.
            if os.name != "nt":
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            sock.bind((ip, self.port))
        except OSError as e:  # the address isn't up yet, or the old socket is still closing
            sock.close()
            logging.info("Can't listen on %s:%s yet: %s", ip, self.port, e)
            return
        server = _server(self.app, ip, self.port)
        server.config.lifespan = "off"  # the app's startup tasks run once, on 127.0.0.1
        task = asyncio.create_task(server.serve(sockets=[sock]))
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        self.ip, self._server, self._warned = ip, server, False
        logging.info("Listening on Tailscale: %s:%s", ip, self.port)

    def _close(self) -> None:
        """Stop the old server. Jobs still streaming over it finish on their own."""
        if self._server:
            self._server.should_exit = True
        self.ip = self._server = None

    async def run(self) -> None:
        while True:
            try:
                await self.check()
            except Exception:
                logging.exception("Tailscale check failed; trying again")
            await asyncio.sleep(self.every)

    async def stop(self) -> None:
        self._close()
        if self._tasks:
            await asyncio.wait(self._tasks, timeout=5)


async def serve(app, hosts: list[str], port: int, tailscale: TailscaleListener | None = None) -> None:
    servers = [_server(app, h, port) for h in hosts]
    for s in servers[1:]:
        s.config.lifespan = "off"  # startup tasks run once
    watcher = asyncio.create_task(tailscale.run()) if tailscale else None
    try:
        await asyncio.gather(*(s.serve() for s in servers))
    finally:
        if watcher and tailscale:
            watcher.cancel()
            await tailscale.stop()


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="pcbridge-agent")
    p.add_argument("--root", type=Path, default=None)
    p.add_argument("--port", type=int, default=None)
    p.add_argument("--host", action="append", default=None, help="override listen address(es)")
    p.add_argument("--print-code", action="store_true", help="print the pairing code and exit")
    args = p.parse_args(argv)

    settings = Settings.load(args.root or default_root())
    if args.port:
        settings.port = args.port
    logs = settings.root_path / "logs"
    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s %(levelname)s %(name)s: %(message)s",
        handlers=[
            RotatingFileHandler(logs / "agent.log", maxBytes=5_000_000, backupCount=3),
            logging.StreamHandler(sys.stdout),
        ],
    )
    app = create_app(settings)
    if args.print_code:
        print(app.state.pairing.ensure_code())
        return 0

    hosts = args.host or settings.bind_hosts or ["127.0.0.1"]
    auto = not (args.host or settings.bind_hosts)
    logging.info(
        "PC Bridge agent root=%s listening on %s:%s%s",
        settings.root_path,
        hosts,
        settings.port,
        " (plus Tailscale once it's connected)" if auto else "",
    )
    asyncio.run(serve(app, hosts, settings.port, TailscaleListener(app, settings.port) if auto else None))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
