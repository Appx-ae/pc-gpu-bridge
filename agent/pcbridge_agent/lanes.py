# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
"""Which jobs may use the light lane: quick, read-only checks that never touch the GPU.

A light job runs beside the GPU job instead of waiting behind it, so a status check sent while an
hour-long render holds the GPU slot answers at once. The rule is deliberately strict: anything it
doesn't recognise (an unknown program, a script file, a command that writes files or starts
another program) waits for the GPU slot as before. A light job's outputs aren't collected, which
is why only commands that don't write files qualify.
"""

from __future__ import annotations

import re
from pathlib import Path

# Programs that only report something. nvidia-smi also has options that change the GPU (reset,
# power limit…), so only its query options count.
LIGHT_PROGRAMS = {"where", "whoami", "hostname", "tasklist", "ipconfig", "systeminfo"}
# Case matters: -L lists the GPUs, -l repeats forever.
NVIDIA_SMI_FLAGS = (
    "--query",
    "--format",
    "-q",
    "-L",
    "--list-gpus",
    "-i",
    "--id",
    "-d",
    "--display",
    "-x",
    "--xml",
)
GIT_READ = {
    "status",
    "log",
    "rev-parse",
    "branch",
    "diff",
    "show",
    "remote",
    "describe",
    "ls-files",
    "version",
}
SHELLS = {"powershell", "pwsh", "cmd"}
PS_FLAGS = {
    "-command",
    "-c",
    "-noprofile",
    "-nop",
    "-noninteractive",
    "-noni",
    "-nologo",
    "-executionpolicy",
    "-ep",
    "-ex",
}
CMD_FLAGS = {"/c", "/d", "/q", "/s"}
MAX_SHELL_TEXT = 2000

# First word of each part of a shell command (parts are split at ; | & and new lines).
LIGHT_WORDS = {
    "where", "where.exe", "whoami", "hostname", "tasklist", "ipconfig", "systeminfo", "nvidia-smi",
    "dir", "ls", "gci", "gc", "type", "cat", "echo", "gcm", "gps", "gcim", "gwmi", "gi", "gp",
    "select", "sort", "ft", "fl", "%", "?", "ver", "set", "path", "vol",
    "foreach-object", "where-object", "select-object", "sort-object", "group-object", "measure-object",
    "compare-object", "write-output", "write-host", "out-string", "out-host", "join-path", "split-path",
    "resolve-path", "test-path", "test-connection", "test-netconnection",
}  # fmt: skip
LIGHT_VERBS = ("get-", "format-", "convertto-", "convertfrom-")
# A part starting with one of these only looks something up: program names after it are just words.
LOOKUPS = {"where", "where.exe", "gcm", "get-command", "get-process", "gps", "tasklist", "test-path", "echo",
           "write-output", "write-host", "dir", "ls", "gci", "get-childitem", "get-item", "gi"}  # fmt: skip

# GPU or heavy programs, and anything that starts or downloads other programs: never light.
HEAVY = {
    "ffmpeg", "ffprobe", "ffplay", "blender", "python", "python3", "pythonw", "py", "pip", "pip3", "conda",
    "uv", "uvx", "torch", "comfy", "comfyui", "ollama", "whisper", "docker", "wsl", "node", "npm", "npx",
    "pnpm", "yarn", "bun", "deno", "claude", "winget", "choco", "scoop", "msiexec", "cargo", "rustc", "make",
    "cmake", "msbuild", "dotnet", "java", "javac", "gradle", "mvn", "go", "nvcc", "handbrakecli", "magick",
    "7z", "robocopy", "xcopy", "start", "start-process", "saps", "start-job", "invoke-expression", "iex",
    "invoke-command", "icm", "invoke-item", "ii", "start-bitstransfer", "invoke-webrequest", "iwr",
    "invoke-restmethod", "irm", "curl", "wget", "stop-process", "kill", "taskkill", "shutdown",
    "restart-computer",
}  # fmt: skip
# Words for commands that write, move or delete files.
WRITES = {
    "out-file", "set-content", "add-content", "new-item", "ni", "remove-item", "rm", "del", "erase", "rd",
    "rmdir", "ri", "copy-item", "copy", "cp", "cpi", "move-item", "move", "mv", "mi", "rename-item", "ren",
    "rni", "mkdir", "md", "export-csv", "export-clixml", "tee-object", "tee", "expand-archive",
    "compress-archive", "set-item", "si", "clear-content", "writealltext", "writeallbytes", "writealllines",
    "appendalltext", "delete", "create", "createtext", "set-itemproperty", "sp",
}  # fmt: skip

_ALLOWED_EXE = re.compile(r"\b(where|whoami|hostname|tasklist|ipconfig|systeminfo|nvidia-smi)\.exe\b")
_PROGRAM_FILE = re.compile(r"\.(ps1|psm1|bat|cmd|py|pyw|exe|com|vbs|js|mjs|msi|sh|jar)\b")
_HARMLESS_REDIRECT = re.compile(r"\d?>\s*(\$null|nul)\b|\d>&\d")
_TOKEN = re.compile(r"[a-z0-9_.\-]+")
_FIRST_WORD = re.compile(r"[a-z0-9_.\-%?]+")
_ASSIGN = re.compile(r"^\$[\w:]+\s*=\s*")
_STATIC_CALL = re.compile(r"^\[[\w.]+\](::\w+)?")


def _program(argv0: str) -> str:
    return Path(argv0.replace("\\", "/")).name.lower().removesuffix(".exe")


def _tokens(text: str) -> set[str]:
    return {t.removesuffix(".exe") for t in _TOKEN.findall(text)}


def _light_part(part: str) -> bool:
    """One command of a shell line (between ; | & or new lines)."""
    part = _ASSIGN.sub("", part.strip())
    variable = part.startswith("$") and not part.startswith("$(")  # reading $env:PATH and the like
    part = part.lstrip("(@$ {\t")
    if not any(c.isalnum() for c in part):
        return True  # nothing that can name a program (a split-off quote or bracket)
    lookup = False
    if variable:
        if "(" in part:
            return False  # a method call could start anything
    elif part.startswith("["):  # a .NET static call: [Environment]::GetEnvironmentVariable(…)
        if not _STATIC_CALL.match(part):
            return False
    else:
        m = _FIRST_WORD.match(part)
        word = m.group(0) if m else ""
        if not (word in LIGHT_WORDS or word.startswith(LIGHT_VERBS)):
            return False
        lookup = word in LOOKUPS and not any(c in part for c in "({`")
    words = _tokens(part)
    if words & WRITES:
        return False
    return lookup or not (words & HEAVY)


def _light_shell_text(text: str) -> bool:
    text = text.lower()
    if not text.strip() or len(text) > MAX_SHELL_TEXT:
        return False
    text = _HARMLESS_REDIRECT.sub(" ", text)
    if ">" in text or "`" in text or _PROGRAM_FILE.search(_ALLOWED_EXE.sub(" ", text)):
        return False  # writes to a file, hides words from this check, or runs a script/program file
    return all(_light_part(p) for p in re.split(r"[;|&\n\r]+", text))


def _shell_command(prog: str, args: list[str]) -> str | None:
    """The command text a ``powershell``/``cmd`` job runs, or None when its options aren't the usual ones."""
    flags = PS_FLAGS if prog in ("powershell", "pwsh") else CMD_FLAGS
    for i, arg in enumerate(args):
        low = arg.lower()
        if prog == "cmd" and low == "/c":
            return " ".join(args[i + 1 :])
        if prog != "cmd" and low in ("-command", "-c"):
            return " ".join(args[i + 1 :])
        if low in flags:
            continue
        if (
            prog != "cmd"
            and not low.startswith("-")
            and i > 0
            and args[i - 1].lower() in ("-executionpolicy", "-ep", "-ex")
        ):
            continue  # the policy's value ("Bypass")
        if prog != "cmd" and not low.startswith("-"):
            return " ".join(args[i:])  # powershell runs the first non-option words as a command
        return None  # -File, -EncodedCommand, /k (keeps cmd open)…: not a quick check
    return None


def _light_git(args: list[str]) -> bool:
    i = 0
    while i < len(args):
        a = args[i]
        if a in ("-C", "-c"):
            i += 2
            continue
        if a.startswith("--"):
            i += 1
            continue
        return a in GIT_READ
    return False


def is_light(kind: str, argv: list[str]) -> bool:
    """Whether a job is a quick, read-only check that can run beside the GPU job."""
    if kind != "run" or not argv:
        return False  # ComfyUI, Claude workers and installs keep their own lanes
    prog = _program(argv[0])
    args = argv[1:]
    if prog in LIGHT_PROGRAMS:
        return True  # their arguments are names to look up, never commands
    if prog == "nvidia-smi":
        return all(not a.startswith("-") or a.startswith(NVIDIA_SMI_FLAGS) for a in args)
    if prog == "git":
        return _light_git(args)
    if prog in SHELLS:
        text = _shell_command(prog, args)
        return text is not None and _light_shell_text(text)
    return False
