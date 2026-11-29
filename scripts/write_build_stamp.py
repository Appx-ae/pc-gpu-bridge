#!/usr/bin/env python3
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Write a build stamp (commit, date, version, fingerprint) into a source file before a release build.

Usage: write_build_stamp.py --fingerprint <fp> --format json|py|ts|rs --out <path> [--spdx <id> --holder <name>]
Reads GITHUB_SHA and GITHUB_REF_NAME in GitHub Actions, and falls back to git locally.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path


def git(*args: str) -> str:
    try:
        return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return ""


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fingerprint", required=True)
    ap.add_argument("--format", choices=["json", "py", "ts", "rs"], required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--spdx", help="add the license header line (needs --holder)")
    ap.add_argument("--holder")
    a = ap.parse_args()

    commit = os.environ.get("GITHUB_SHA") or git("rev-parse", "HEAD") or "dev"
    date = git("show", "-s", "--format=%cs", commit) if commit != "dev" else ""
    ref = os.environ.get("GITHUB_REF_NAME", "")
    version = ref if ref.startswith("v") else (git("describe", "--tags", "--always") or "dev")
    stamp = {
        "commit": commit,
        "short": commit[:7],
        "date": date or "unknown",
        "version": version,
        "fingerprint": a.fingerprint,
    }

    if a.format == "json":
        text = json.dumps(stamp, indent=2) + "\n"
    elif a.format == "py":
        body = "".join(f"    {json.dumps(k)}: {json.dumps(v)},\n" for k, v in stamp.items())
        text = "# Written by write_build_stamp.py at build time.\nBUILD = {\n" + body + "}\n"
    elif a.format == "ts":
        text = "// Written by write_build_stamp.py at build time.\nexport const BUILD = " + json.dumps(stamp, indent=2) + " as const;\n"
    else:
        text = "// Written by write_build_stamp.py at build time.\n" + "".join(
            f"pub const BUILD_{k.upper()}: &str = {json.dumps(v)};\n" for k, v in stamp.items()
        )
    if a.spdx and a.holder and a.format != "json":
        c = "#" if a.format == "py" else "//"
        year = (date or "")[:4] or "2026"
        text = f"{c} SPDX-License-Identifier: {a.spdx}\n{c} Copyright (c) {year} {a.holder}\n" + text
    out = Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(text, encoding="utf-8")
    print(f"Build stamp {stamp['short']} ({stamp['date']}, {stamp['version']}) written to {out}")


if __name__ == "__main__":
    main()
