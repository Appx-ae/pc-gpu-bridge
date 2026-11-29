#!/usr/bin/env python3
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Check, or add with --fix, the license header at the top of every source file."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

SPDX = "SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0"
COPYRIGHT = "Copyright (c) 2026 walidriachy"
COMMENT = {".rs": "//", ".ts": "//", ".tsx": "//", ".js": "//", ".py": "#", ".sh": "#"}


def source_files(root: Path) -> list[Path]:
    out = subprocess.run(["git", "ls-files"], cwd=root, capture_output=True, text=True, check=True).stdout
    return [root / f for f in out.splitlines() if Path(f).suffix in COMMENT and (root / f).is_file()]


def has_header(text: str) -> bool:
    return SPDX in "\n".join(text.splitlines()[:5])


def add_header(path: Path, text: str) -> str:
    c = COMMENT[path.suffix]
    header = f"{c} {SPDX}\n{c} {COPYRIGHT}\n"
    if text.startswith("#!"):
        first, _, rest = text.partition("\n")
        return f"{first}\n{header}{rest}"
    return header + text


def main() -> int:
    fix = "--fix" in sys.argv
    root = Path(__file__).resolve().parent.parent
    missing = []
    for path in source_files(root):
        text = path.read_text(encoding="utf-8")
        if has_header(text):
            continue
        if fix:
            path.write_text(add_header(path, text), encoding="utf-8")
        missing.append(path.relative_to(root))
    if fix:
        print(f"Added the license header to {len(missing)} files.")
        return 0
    if missing:
        print("These files are missing the license header (run: python3 scripts/check_headers.py --fix):")
        for m in missing:
            print(f"  {m}")
        return 1
    print("Every source file has the license header.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
