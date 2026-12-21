## What's New in PC Bridge v0.1.18

### Highlights
- **Signed and checked by Apple:** PC Bridge for Mac opens from Applications with a normal Open question. No more "Open Anyway" in System Settings.

### Fixes & Polish
- **Checking a download:** The command that proves your copy is the real one works again.

---

## Download

| Computer | File | What to do |
|---|---|---|
| **Mac** (Apple Silicon M1/M2/M3/M4) | `PC Bridge.dmg` | Open it, drag PC Bridge to Applications and open it from there. It's signed and checked by Apple |
| **Windows PC** | `PC Bridge Setup.exe` | Run it. If Windows shows "Windows protected your PC", click **More info → Run anyway** |

Set up the **PC first**, then the Mac — each app has a step-by-step wizard.
Full beginner guide: [docs/GUIDE.md](https://github.com/walidriachy/pc-gpu-bridge/blob/main/docs/GUIDE.md)

The Windows app is not code-signed (that costs money each year), which is why Windows warns you the first time.

## Is my copy real?

The only official PC Bridge is the one on [this project's releases page](https://github.com/walidriachy/pc-gpu-bridge/releases). It's free. If you paid for PC Bridge, you were sold a copy.

To check a download, either:
- run `gh attestation verify "<downloaded file>" --repo Appx-ae/pc-gpu-bridge` (needs the [GitHub CLI](https://cli.github.com)); it confirms the file was built from this repository by its own release workflow, or
- compare its SHA-256 checksum with `SHA256SUMS.txt` on the same release page (`shasum -a 256 "<file>"` on Mac, `certutil -hashfile "<file>" SHA256` on Windows).

The app's **Settings → About** shows its build (commit and date) and links back here.
