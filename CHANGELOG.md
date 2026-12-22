# Changelog

All notable changes are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed
- **An open window no longer holds an update back.** With its window open, PC Bridge used to wait for a click, for days if nobody was there. It now also updates when no job is running and nobody has used the computer for 10 minutes, then opens its window again. A full-screen film, game or presentation counts as using it.

## [0.1.19] — 2026-12-22

### Fixed
- **A job could run an old version of a file you just edited.** Before a job, PC Bridge only compared file sizes, so an edit that kept the size (one digit, say) wasn't sent. It now compares the time too, and the contents when only the time differs. Results coming back to the Mac are checked the same way.
- **An old saved result could be reused after an edit.** Running the same script again returned the saved result even when a file it imports had changed. Scripts, Blender scenes, numbered frames and file lists now always run again.
- **Deleted files came back, and new results became `*.sync-conflict-*` copies.** Files you delete on the Mac are now removed from the PC before the job starts (they stay in the PC folder's `.stversions` for 14 days), so the deletion can't collide with the new files.

## [0.1.18] — 2026-12-21

### Changed
- **Mac: signed and checked by Apple.** PC Bridge for Mac is now signed with an Apple Developer ID and checked by Apple, so it opens from Applications with a normal **Open** question. No more "Open Anyway" in System Settings. The app you already have updates itself as before.

## [0.1.17] — 2026-12-21

### Added
- **What's new, in the app.** After an update, the notice on Status shows what changed, on the Mac and now on the PC too. Continue closes it for good.
- **Restart to update.** When an update is ready while the window is open, PC Bridge says so once. The button is on Status, in Settings and in the menu bar or tray.

### Changed
- **Updates don't interrupt.** PC Bridge restarts by itself only while its window is closed and the PC has no job running or waiting. On the Mac that is new.

## [0.1.16] — 2026-12-16

### Fixed
- **PC not reachable from the Mac after Windows or Tailscale restarts.** The PC's helper looked for Tailscale only once, when it started. If Tailscale connected later, or restarted to update, the helper kept answering on the PC itself but not to the Mac until it was restarted. It now checks every 15 seconds and opens its Tailscale address again by itself.
- **"Can't reach the PC" when the Mac can't look up its name.** When macOS stops finding the PC's Tailscale name, PC Bridge now asks Tailscale for the address directly. Folder copying uses that address too.

## [0.1.15] — 2026-12-06

### Fixed
- **PC wizard: "FFmpeg: winget (App Installer) is missing" when FFmpeg was already installed.** Step "Install the tools" said winget was missing even though winget had just run and answered "already installed, no newer version". It now says winget is missing only when it can't start, and its "already installed" answer is no longer reported as a failure. The tool check also looks in winget's own folder (`%LOCALAPPDATA%\Microsoft\WinGet\Packages`) for FFmpeg and Syncthing and adds that folder to the user PATH when Windows can't find them by name, and it keeps the app's own PATH plus winget's folders when it re-reads PATH after an install.

## [0.1.14] — 2026-12-04

### Added
- **Names Windows can't use.** A file or folder whose name ends with a space or a dot, contains `< > : " | ? *`, or is a name Windows keeps for itself (CON, NUL, COM1, "nul.txt"…) never copied to the PC, and nothing said so. The Mac now checks your shared folders in the background (at most once an hour) and a notice on Status lists them, with a Rename button for each that shows the new name. Nothing is renamed unless you click, and a name that's already taken is never overwritten.
- **Says when copying is stuck.** If a folder's copy to the PC hasn't moved for 10 minutes, the "Copying folders" notice turns into "Copying is stuck" and says why when the Mac can tell (names Windows can't use, the PC not connected, the files it's waiting on), or what usually causes it.
- **Spots jobs that may be stuck.** When a job on the PC has printed nothing for 5 minutes, its card on Live and its row on Jobs say "No output for 7 min — it may be stuck" next to Cancel. Nothing is stopped for you. (Needs the PC helper from this version; with an older one nothing changes.)
- **Quick checks no longer wait behind GPU jobs.** Short commands that don't use the graphics card, like `where ffmpeg`, `git status`, `nvidia-smi` or a PowerShell lookup, now run beside a long GPU job instead of queueing behind it, so one stuck check can't hold up a render either. Everything else still uses the GPU one job at a time, exactly as before; when PC Bridge isn't sure, the command waits for the GPU. Live shows "1 quick job running alongside" while one runs. It's on by default; switch it off in PC Bridge on the PC → Settings → Helper (the Mac shows the current setting under Settings → Paired PC).
- **See the time the PC saves you.** Status shows "In the last 7 days the PC saved you about 2 h 40 min · 37 jobs" under "Why each job went where". It only counts jobs this Mac has run itself at least 3 times, comparing its measured time with the real time via the PC (sending files and bringing results back included), never below zero; other jobs are left out and counted in the small print. With nothing measured, the line doesn't show.
- **Checks on the copy service.** Once a minute, in the background, the Mac checks that the program copying your folders (Syncthing) answers, on the Mac and on the PC. If it stops answering for 3 checks in a row or isn't running, a notice on Status says so, with "Restart it" (this Mac) or "Restart it on the PC". Nothing is restarted unless you click. (The PC part needs the PC helper from this version; with an older one only the Mac is checked.)
- **Send to PC from Finder.** Settings → "Send to PC from Finder" → "Add PC actions to Finder" adds three Quick Actions (right-click a file → Quick Actions): **Encode on PC** (H.264 on the PC's graphics card → "name (PC).mp4"), **Upscale on PC** (images and videos resized to twice their size, a sharp resize and not AI → "name (2x)") and **Transcribe on PC** (speech to text with Whisper → "name (transcript).txt"). The result lands next to the original and never replaces a file ("name (PC 2).mp4"…); notifications say when each starts and finishes. A file outside the shared folders gets "Move it into a shared folder first". Transcribe only runs when the PC reports Whisper, which can now be installed from PC Bridge on the PC → Settings → Programs (PC helper from this version). Nothing is added to Finder until you click, and "Remove" takes them away again.
- **Previews on the Jobs page.** Finished jobs that made an image or a video show a small preview (videos with a play badge); click it to open the file. Previews are made by macOS's Quick Look in the background, only for rows on screen, and kept in a cache capped at 200 MB. A deleted output simply shows no preview.
- **Run later.** On Live, a job that hasn't started has a "Run later" button: **Tonight 1 am** (on the PC's clock) or **When I'm away** (once nobody has used the PC's keyboard or mouse for 10 minutes). Held jobs show in a "Later" group at the top of the Queued lane with their time ("Tonight 1:00", "When you're away from the PC"); they don't hold up other jobs, start on their own, and "Cancel schedule" or Cancel works on them. The PC stays awake while it holds a job, so it doesn't miss it. Claude can do the same: `pc_run_task` takes `run_at` ("tonight", "23:30" or an ISO time) and `when_idle`. (Needs the PC helper from this version; with an older one the button doesn't show and Claude's job runs at once, and says so.)
- **PC disk space and clean-up.** Settings → PC storage shows the free space on the PC drive PC Bridge uses (and the system drive, if different) with a thin bar, and how much space PC Bridge's own files take. "Clean up" lists exactly what it will delete — finished job folders, saved results and scratch folders older than 7 days — asks first, then says how much it freed. It never touches your shared folders, jobs still waiting or running, results the Mac hasn't fetched yet, or anything outside PC Bridge's folder. A notice on Status warns when that drive has less than 10 GB or 5% free. Sizes are measured in the background every 10 minutes. (Needs the PC helper from this version; hidden otherwise.)
- **AI models on the PC.** Settings → "AI models on the PC" shows what takes space: "Ollama · 4 models · 31 GB" and "ComfyUI · 12 files · 48 GB". Open either to see each model, biggest first (models loaded in memory are marked), and Delete one after a confirmation that names it and its size. "Download an Ollama model" (like `llama3.2:3b`) starts the download on the PC as a normal job you can follow on Live. Only files inside ComfyUI's own models folder can be deleted, never links or folders. The list is made in the background and kept for 10 minutes. (Needs the PC helper from this version; hidden otherwise.)
- **The PC can sleep when PC Bridge is idle.** In PC Bridge on the PC → Settings → Helper, "Put this PC to sleep when PC Bridge is idle" (off unless you turn it on) puts the PC to sleep after 30 minutes (or 15, 60, 120) with no jobs running, waiting or set to run later and nobody using its keyboard or mouse. It only does so once your Mac has woken the PC at least once, so jobs can always wake it again, and never while a job keeps it awake. It's Windows' normal sleep, not shut down. The Mac shows the setting under Settings → Paired PC, with the real time asleep from the PC's own log ("PC slept 6 h this week"); no energy guesses.
- **GPU warnings.** If the PC's graphics card stays at 85 °C or more, or its memory 95% full, for 20 seconds during a job, the Mac sends one notification ("PC GPU is at 88 °C during 'ffmpeg …' — it may slow down or stop") and Status shows an amber notice while it lasts. It uses the readings the menu bar already gets, once per job. Turn it off or pick 80/85/90 °C in Settings → Redirecting.
- **More than one PC.** Settings → Other PCs → "Add another PC" pairs a second PC (yours or a friend's) with the code shown on it. Each heavy job then goes to the PC with the shortest queue (and, for GPU jobs, enough free graphics memory); when they're equally free it stays on your main PC. Status shows a small chip per PC (online, GPU load, queue), and Live and Jobs show which PC ran each job. Extra PCs can be disabled or removed (only that PC's settings and key are removed). Shared folders aren't copied to extra PCs yet: a job sends the files it needs first. With one PC nothing changes, and your settings file isn't rewritten.

### Changed
- **Smoother motion, up to 120 Hz.** The moving dots between Mac and PC, the PC card's glow, the breathing "live" dot and the running bar's shimmer look the same but now only move or fade, so the Mac's graphics chip plays them at the screen's full rate (120 Hz on ProMotion) instead of the page redrawing them.
- **Lighter when hidden.** While the window or menu bar panel is closed, the page stops checking the PC and redrawing; it catches up the moment you open it. When an answer hasn't changed, nothing on screen is redrawn.
- **Jobs page lines up.** Rows without a preview keep the same space, so every job's name starts in the same place.
- **Finder Quick Actions follow the app.** If PC Bridge was moved or reinstalled somewhere else, its own Quick Actions are pointed at the new place when the app starts. Quick Actions you made yourself are never changed, and a test build never repoints them.

### Fixed
- **Colour style swatches were blank.** The preview tiles in Settings → Colour style now show each style's colours.
- **"100%, 1 file to go".** The folder copy notice no longer stays up when nothing is left to copy (only a deletion pending).

## [0.1.13] — 2026-12-04

### Added
- **Colour styles.** Settings → Colour style changes the soft colours behind the glass: Aurora (violet, blue and green), Sunset, Ocean, Forest or Graphite. The main window, setup and the menu bar panel all follow your choice.
- **Notices can be closed.** Each notice on Status (an update, different versions, Claude sessions to restart, folder copying) has a ×. Closed notices go to a bell next to "PC Bridge", where you can read them again, put them back on Status, or clear them one by one or all at once.

### Changed
- **More see-through glass.** The window and the menu bar panel use the Mac's frosted blur with a darker tint and coloured glows, and the menu bar panel has rounded corners and a soft shadow instead of a square one.
- **No scroll bars inside boxes.** Lists still scroll, without the bars.

### Fixed
- **The window could not be moved.** You can drag it again by its top edge or by the "PC Bridge" name.

## [0.1.12] — 2026-12-04

### Fixed
- **The PC's status was slow on Windows (new in 0.1.11).** To show what is loaded on the PC, the helper asked Ollama and ComfyUI on every status check. When one of them wasn't running, Windows took seconds to say so, so the status took about 6 seconds and the Mac app could briefly show the PC as not answering. The helper now checks them in the background every 10 seconds and answers at once.

## [0.1.11] — 2026-12-04

### Added
- **A new design (v2) for the Mac app.** A see-through window with the Mac's own blur. Status shows your Mac and PC with the link between them, four gauges (GPU load, video memory, GPU temperature, PC memory) and why each job went where.
- **Live activity.** A new page with the PC's queue in three lanes (Queued, Running, Done today), Cancel on waiting and running jobs, and a feed of what just happened. The PC runs one job at a time, and the page says so.
- **Menu bar panel.** Click the menu bar icon for a small panel: Auto / PC / Mac, the GPU over the last minute, both computers' memory, what is already loaded on the PC (Ollama models, ComfyUI, Docker) and Wake, Jobs, Pause and Settings buttons. The menu bar icon now shows a small GPU graph and the GPU's use.
- **"PC" route.** Besides Auto and Mac, you can now send every heavy job to the PC.
- **Each job remembers why it went to the PC or stayed on the Mac**, and the Jobs page shows it.

### Changed
- **Setup has a new look** on both computers: your two computers and the link between them on the left with the steps as a checklist, and a "Why" box on each step. On the PC, the pairing code shows as large digits with a countdown to when it runs out, and a new code appears by itself when it does.
- **The Jobs page** shows every job on one line with "Open output", the folder and Cancel.

## [0.1.10] — 2026-11-29

### Changed
- **New license: free for personal use, no selling.** PC Bridge now uses the PolyForm Noncommercial License 1.0.0 instead of MIT. You can still use it, read the code and change it for yourself, but you may not sell it or use it in a business without permission. Versions up to 0.1.9 stay under MIT.
- **The Settings page shows the license** and the address of the official project, so you can check that your copy is the real one.
- **Every release is stamped and provable.** Settings → About shows the build (commit and date). Each release file comes with GitHub build provenance (check it with `gh attestation verify`) and a `SHA256SUMS.txt`, and the README explains how to tell a real copy from a resold one.
- **The app icons carry the copyright** inside the image files.

## [0.1.9] — 2026-11-29

### Changed
- **A new look for both apps.** The Mac and Windows apps have a new dark design: a sidebar with the pages, a live picture of the link between the Mac and the PC at the top of Status, the graphics card's use, memory and temperature as meters, status chips for jobs (Running, Done, Failed) and switches instead of tick boxes. Everything works the same; only the look changed.

### Fixed
- **The PC's status flipped to red and back while a job was running.** When the app asked the PC Bridge helper how it was doing, the helper re-checked every installed program first, including starting Python to look for PyTorch. With a big job keeping the PC busy this could take longer than the app waited, so it showed "helper isn't running" for a moment. The helper now answers at once and re-checks programs in the background, and the apps only show a problem after it lasts about 15 seconds.
- **Status and Jobs took long to load.** The apps now ask for the PC's status, graphics card, jobs and Tailscale at the same time instead of one after another, the Jobs page on the PC asks only for the job list, and coming back to a tab shows what it showed last while a fresh answer loads. "Checking…" and "Loading jobs…" now show a spinner.
- **A long job name ran out of the "Right now" box.** Jobs now show a short name without the setup in front (`$env:…=…;`), long names end in "…" inside the box, and the full command shows when you point at it. The Jobs list uses the same short name.
- **Text ran out of its box in several places (Mac and Windows apps).** The Jobs list keeps every job on one line: the name ends in "…" (point at it for the full command), times no longer wrap, and the buttons stay inside the table ("Open output" is now "Open"). Also fixed: the Mac and PC memory labels squeezed onto two lines, folder names crammed into a tiny column in "Folder copy to the PC", long folder paths in Settings, and the Windows setup's "Advanced: WSL2" box showing its title and text side by side.
- **The file copy program (Syncthing) kept several processor cores busy.** It was checking files almost nonstop: one check of the shared folder ran for 2½ hours, because Xcode, Swift, Android Studio, CocoaPods and Turbo rewrite thousands of build files on every build. Those build leftovers (`.build`, `ios/Pods`, `ios/build`, Android `build`, `.gradle`, `.turbo` and similar caches) are no longer copied; each computer rebuilds its own. Syncthing now also uses at most 2 processor cores, waits 10 seconds after a change instead of 2 so a burst of changes is checked once, and does its full safety re-check every 6 hours instead of every hour. Jobs are unaffected: before a job runs PC Bridge still sends any file the PC is missing, and it brings outputs back itself.

## [0.1.8] — 2026-11-23

### Fixed
- **The folder copy to the PC was very slow.** Both computers rescanned the whole shared folder every minute, which on a big folder (100+ GB, about a million files) kept them re-checking files instead of copying new ones. Now they rescan once an hour (changes are still picked up as they happen). The PC also copies small files (code, scripts, settings) before big videos, and no longer forces every file to disk one at a time.
- **The Mac's copy program restarts by itself.** If Syncthing stops on the Mac, PC Bridge starts it again within a minute (it used to stay stopped until the app was reopened). It now keeps a log at `~/.pcbridge/syncthing/syncthing.log`.

### Changed
- **Jobs never start with half their files.** Before a job runs on the PC, PC Bridge compares the job's folder with the PC and sends the files the PC doesn't have yet. If too much is missing (over 20,000 files or 4 GB), it says so plainly, with how far the folder copy is, and runs the job on the Mac instead.
- **Node projects get their packages on the PC.** `node_modules` is never copied (Mac packages don't work on Windows), so the first time a Node job runs on the PC, PC Bridge installs the project's packages there, and again whenever its package list changes.
- **Mac-only jobs stay on the Mac.** A command that uses Mac-only tools (`osascript`, `/Applications/…`, Homebrew paths …), or a script in a project that only has a Mac build of a program it uses (for example a `mac_arm` headless Chrome), runs on the Mac with the reason, instead of failing on the PC.
- **A job that fails on the PC because something is missing there runs on the Mac.** When a PC job stops with "Cannot find module", "No module named …", "not recognized as a command" or similar, PC Bridge runs it again on the Mac and says why (unless you asked for the PC).
- **See how far the folder copy is.** The Mac's status screen has a **Folder copy to the PC** card (percent, files and GB to go), and Claude has a new `pc_sync_status` tool.

## [0.1.7] — 2026-11-23

### Fixed
- **No more stream of "where.exe — Application Error" windows on the PC.** The PC app's background check looked for Syncthing by running `where.exe` every 15 seconds, and started a new helper or Syncthing whenever it hadn't started the running one itself (for example one left running by the copy of the app before an update). When Windows was short of memory each attempt failed with an error window. Now it looks for Syncthing at most once every 10 minutes, leaves a helper or Syncthing that is already running alone, waits longer and longer (up to 10 minutes) between restarts of a helper that keeps stopping, and programs it starts fail quietly instead of opening error windows.

## [0.1.6] — 2026-11-23

### Fixed
- **PC jobs and PC tools no longer hang with no output after updating from an old version.** Versions before 0.1.4 kept the pairing key in the macOS Keychain. When the key hadn't been moved to `~/.pcbridge/token` yet, a job sent from a Claude session (or Claude starting PC Bridge's tools) asked the Keychain for it, and macOS showed a password window nobody could see, so everything waited forever. Now only the PC Bridge app reads the Keychain, and it moves the key as soon as it starts. If the key file is missing, jobs and tools stop at once with a plain message ("open the PC Bridge app once") and the job runs on the Mac instead.

## [0.1.5] — 2026-11-21

### Changed
- **`pc_run` now lets the smart router choose** (it used to always send to the PC). It weighs past run times, file sizes, free memory on both computers, the PC's queue and whether the PC is asleep, then says where it ran and why. Use `mode: "pc"` to always use the PC. Commands Claude explicitly sends with `npm`, `docker` and the like still go to the PC.
- **A sleeping PC is only woken when it's worth it.** The router now decides before sending Wake-on-LAN: a small job that's quicker on the Mac runs there and the PC stays asleep.
- **The PC's queue is estimated properly.** The PC reports how long a new job would wait, from how long the same programs took before, instead of assuming one minute per queued job.
- **Memory guard both ways.** A job is no longer sent to a PC that doesn't have the memory for it when the Mac does.
- **Honest reasons.** When a job is sent to the PC because you asked, the result says so (and if the Mac would have been quicker).
- **Every PC tool wakes the PC.** `pc_run_task`, `pc_delegate_task`, `pc_gpu`, file copies, `comfy_generate` and `ollama_chat` now wake a sleeping PC first instead of failing.
- **The PC stays awake between jobs.** It stays awake 10 minutes after each job, so a follow-up job doesn't have to wake it. `pc_wake` can keep it awake longer (`minutes`, up to 2 hours).
- **GPU jobs get the whole graphics card.** Before a GPU job starts, the PC unloads Ollama models that are sitting in graphics memory from earlier chats. The job's log says which were unloaded.
- **A notification when a long PC job finishes.** PC jobs that take a minute or more show a Mac notification when they're done (or failed), so you can look away while they run. Turn it off in Settings → Redirecting.
- **Updates refresh Claude's setup by themselves.** After PC Bridge updates, it rewrites the parts of Claude's setup you had installed (routing rules in CLAUDE.md, helper commands), so new rules and tools arrive without running setup again. The status screen shows **Updated to …** with a **See what's new** button.
- **"Start a new Claude session" reminder.** Claude sessions opened before PC Bridge's setup changed keep the old setup. The status screen now says how many are still open, and that Claude Desktop needs a quit and reopen.
- **PC and Mac stay on the same version.** Both apps now check for updates every hour (was every 6 hours), and the Mac's status screen says when the PC is on a different version.
- **Less Mac memory while the window is closed.** Closing the window now really closes it (PC Bridge keeps running in the menu bar) instead of keeping it hidden, which frees about 100 MB. It reopens from the menu bar as before.
- **Claude knows which tools only read.** Every PC Bridge tool now carries MCP hints (a title, whether it only reads, whether it can change or delete files), so Claude apps can ask before the ones that change things.

## [0.1.4] — 2026-11-21

### Changed
- **The router now really learns from both machines.** Every time a heavy job runs, PC Bridge writes down how long it took, on the Mac or on the PC, and uses that to choose next time. Before, it only remembered PC jobs, and it counted the whole trip there and back (sending files, waiting in line, bringing results back) as if it were the PC's work, so the PC looked slower than it is. Now it keeps the PC's real working time apart from the waiting and the file transfers, and adds those once.
- It tells jobs apart: `python train.py` and `python tiny.py` are learned separately, as are different ffmpeg codecs, Blender scripts, npm scripts and Ollama models. The Mac's and the PC's numbers are only compared when they come from the same kind of job, and recent runs count more than old ones.
- Small jobs (inputs under 1 MB) were estimated up to 1000 times too long once they had been learned. They are now measured the same way they are estimated.
- Results the PC already had (from its result cache) and failed jobs aren't learned from. Your existing history is kept and upgraded on first start; old PC timings, which included the round trip, are no longer used for learning.
- **ComfyUI images wait their turn for the graphics card.** A ComfyUI image job now takes the same single GPU slot as a render or a PyTorch job, so two of them no longer run on the graphics card at the same time and run out of memory. While it waits, it shows in the queue like any other job and can be cancelled. If ComfyUI is busy for a moment and doesn't answer, PC Bridge keeps waiting instead of handing the card to the next job; if it stops answering for 2 minutes, PC Bridge stops our image and only then frees the card.
- The PC's job summary now says how long a job waited in line (`queue_secs`) and whether it came from the cache (`cached`). `duration` is now only the time the program itself ran, not the time spent collecting its results.

### Fixed
- **Safer file sync.** Files sent to the PC are written under a temporary name and swapped in only when complete, so a job or the sync never sees half a file. When a synced file is overwritten or deleted, Syncthing now keeps the old copy for 14 days in a hidden `.stversions` folder inside the shared folder, instead of it being gone. `.git` and `.claude` folders are no longer synced: two computers writing one Git repository at once can corrupt it. Changes are sent after 2 seconds instead of 10. Folders shared by earlier versions pick up these settings the next time the Mac app starts.
- **Automatic updates never cut off a job.** The PC app already skipped updating while a job ran; it now also waits for jobs still in the queue, and if a job starts while the update downloads, it waits for that job to finish (up to 3 hours, then tries again later) before restarting.
- **The Jobs list survives a restart.** The PC now reloads the last 7 days of jobs when it starts, so the list no longer empties after a reboot or an update. A job that was still running when PC Bridge stopped shows as "Stopped (PC Bridge restarted)".
- **No more Mac password prompt after every update.** The pairing key used to live in the macOS Keychain. Because PC Bridge is signed for free (ad hoc), every update looked like a new app to macOS, which asked for your Mac password again, and until someone answered, nothing could reach the PC. The key now lives in `~/.pcbridge/token`, a file only your Mac user can read (the same way the PC keeps its copy). It is moved there automatically the first time 0.1.4 starts: macOS may ask one last time. If it does, type your password only into that macOS window, never into Claude or any chat.
- **A refused key is no longer reported as "PC asleep".** When the PC is on but doesn't accept this Mac's key, PC Bridge now says so right away ("Pair again: Settings → Run setup again") instead of sending Wake-on-LAN, waiting 90 seconds and saying the PC couldn't be reached. The menu bar and the status screen say the same.
- **Pairing the same Mac again no longer adds a duplicate.** Each Mac now has a permanent id. Pairing again replaces its old entry on the PC, and the old key stops working. The first time 0.1.4 starts, the Mac also removes the extra copies earlier versions left behind (for example "Walid's MacBook Pro" listed three times). **Unpair** on the Mac now tells the PC to forget this Mac too, and the PC app's **Settings → Pairing** lists the paired Macs with a **Remove** button.
- **Diagnostics name buttons that really exist.** Some "how to fix" tips pointed to buttons that don't exist ("Pair again", "Connect to Claude", "Setup → step 2"). Every tip on the Mac and the PC now names the real path, for example *Settings → "Run setup again" → "Pair with your PC"* or *Settings → "Reconnect to Claude"*.
- **Cancel really stops the job on the PC.** Many jobs start the real work as a second program (PowerShell starting ffmpeg, `npm` starting node, Claude starting its tools). Cancel used to stop only the first one, so the real work kept running on the graphics card and the job didn't end until it finished by itself. Now Cancel (and the install time limit) stops the whole job: on Windows with `taskkill /T`. Pressing **Ctrl-C** on a command that went to the PC now also cancels it on the PC, instead of leaving it running there.
- **Commands no longer get garbled on their way to the PC.** Numbers such as `1.5` or `29.97`, sentences in a prompt (`"a red car. 4k"`) and PowerShell code were mistaken for file names and replaced with a PC folder path, so the job failed and quietly ran on the Mac instead. Now a relative argument is only treated as a file when that file really exists. A Mac path inside a shared folder is translated even when it doesn't exist yet (a new output folder), and Mac paths inside PowerShell or `cmd` code are translated and put in quotes, so folder names with spaces (like "Created Apps in claude") keep working. `cmd /c …` is no longer refused by the PC as an "outside the folder" path.
- A ComfyUI image that failed inside ComfyUI (for example, the graphics card ran out of memory) is now reported as failed instead of "done" with no images.

## [0.1.3] — 2026-11-21

### Added
- **Missing programs: a clear message and a one-click install.** When a job needs a program the PC doesn't have, the job now says exactly what's missing, for example *"Blender isn't installed on the PC. Ask Claude to install it (tool pc_install, program "blender"), or on the PC open PC Bridge → Settings → Programs → Install."* The PC notices when the program can't be started (exit code 127), when a Python job reports `No module named 'torch'` (or `torchvision`, `torchaudio`), and when a script's shell says a known program "is not recognized" or "not found" (only real shell messages, not other errors that happen to name a program). A job that ran a different Python (a venv, conda, `py -3.11`) is told to install the package into that Python with pip instead, because `pc_install` only fills the PC's main Python. As before, a job the PC accepted is never run again on the Mac.
- **New Claude tool `pc_install`** (15 tools now). It installs one program on the PC: `ffmpeg`, `blender`, `pytorch`, `ollama`, `node`, `docker` or `git`. Claude is told to ask you first and to warn you that Windows may show a "Yes" prompt on the PC. `pc_run`, `pc_docker` and `pc_node_build` results end with a note when a program was missing, and `pc_status` adds a "Programs on the PC: installed … · not installed …" line (the PC's status now also reports `pytorch` and `git`, and finds Blender outside PATH).
- **The CLAUDE.md block has one new line:** if a job fails because a program is missing on the PC, offer to install it with `pc_install` (ask the user first). Click **Settings → Reconnect to Claude** on the Mac to add it to an existing setup.
- **PC: Settings → Programs.** Every program PC Bridge can install, what it's for, its size, and ✅ **Installed** or an **Install** button. It shows the free space on the Windows drive, warns under 10 GB, turns off **Install** when a program won't fit, and keeps the installer's last lines under **Show what the installer said**.
- **PC wizard, step 6: "PyTorch (GPU)"** (about 6 GB) next to Ollama and ComfyUI, with a free-space check on drive C:. The wizard's final GPU test needs it.
- **PC helper: `GET /programs` and `POST /programs/install`.** Only programs from a fixed catalog can be installed, with winget or pip, in their normal Windows place, never in the PCBridge or shared folders. The helper checks for the program's size plus 2 GB of free space first (otherwise it answers with how much is free and needed), and a second request for the same program follows the install already running, even when both arrive at the same moment. winget's "already installed" answer counts as success; "installed, restart the PC to finish" counts as success and says to restart (in `pc_install` and on the Programs card), and "restart before installing" says to restart and try again. pip installs PyTorch without keeping a second copy of the download in its cache.
- **Installs don't hold up jobs.** Installs have their own lane, one at a time, so a long PyTorch download or a Windows "Yes" prompt nobody is there to click never makes `pc_run` or `pc_delegate_task` wait, and an install doesn't wait for a long render. If a winget install shows no progress for 90 seconds, its log says Windows may be waiting for someone to click **Yes** on the PC. After 20 minutes without progress (or 3 hours in all) the install is stopped with a plain explanation.
- The job summary has new `missing` (the missing program's key, or `null`) and `restart_needed` fields.

### Changed
- **Faster jobs on big shared folders.** To find a job's results, the PC now looks only in the folder the job ran in (2 levels of sub-folders; all of it for worker-Claude jobs) and in folders named on the command line inside the PCBridge folder (up to 32; for Blender's `-o //renders/…`, the `.blend` file's folder), with a 5-second limit per check. Before, it listed the whole folder before and after every job, which took 20–45 s on very big shared folders. **Limitation:** files a job writes anywhere else in a shared folder still reach the Mac through Syncthing, but aren't listed as the job's outputs, copied into the job folder or reused by the result cache.
- **`python` jobs run the PC's own Python.** A bare `python` or `python3` now runs the Python that PyTorch is installed into. PC Bridge's private Python and the Microsoft Store placeholder (which only opens the Store) are skipped; a Python installed from the Microsoft Store is used.
- **Blender is found even when it isn't on PATH.** Blender's installer doesn't add itself to PATH, so the PC also looks in `C:\Program Files\Blender Foundation\` and uses the newest version.
- When the PC refuses a request because space is low or winget/Python is missing, the Mac shows the PC's own plain sentence instead of "HTTP 507 …" / "HTTP 503 …". This also applies to the existing Ollama and ComfyUI messages.
- "Program not found on the PC" now adds "(it isn't installed there, or Windows can't find it)".

### Fixed
- **Mac: "PC Bridge is damaged and can't be opened" (0.1.2).** The Mac app only had the compiler's temporary signature. It's now signed ad-hoc (free, no Apple certificate) before the `.dmg` and the update file are made, so macOS offers the normal **Open Anyway** instead. The release workflow checks the signature of the app, the update file and the `.dmg`, and stops if one is missing.
- **Mac: the app couldn't update itself after "Open Anyway".** macOS sometimes ran a hidden, read-only copy of the app (App Translocation). At start, PC Bridge now removes the "downloaded from the internet" mark from `/Applications/PC Bridge.app` and restarts from there once. If it isn't in Applications, it asks you to move it there. It only restarts from Applications when the copy there is the same version; a new version opened straight from the `.dmg` asks you to drag it into Applications instead of starting the old one. If Claude's connection or the helper commands still point at the hidden copy (connected while 0.1.2 ran from there), PC Bridge points them at the Applications copy again. 0.1.2 installs that run from the hidden copy can't update themselves: install 0.1.3 by hand once (see the guide).
- Text from a program's output is no longer garbled when a non-English character is split between two reads.

## [0.1.2] — 2026-11-21

### Added
- **Automatic updates.** Both apps check for a new signed version a couple of minutes after they start and then every 6 hours. They install it and restart by themselves, and the PC waits until a running job has finished. **Settings → Check for updates now** checks right away. Updates are signed with the project's key, so a download that isn't signed is refused. You install **0.1.2 by hand once**; every later version arrives by itself.
- **The PC helper updates itself.** When the Windows app starts and finds an older helper still running (an update replaces the app, but the old helper keeps going), it stops the old one, installs the new one and starts it again.
- **Settings → Restart the helper** (Windows).
- **Tailscale stays connected.** Once paired, PC Bridge checks every minute. If Tailscale isn't open, it opens it. If Tailscale was disconnected, it connects it again. If Tailscale is signed out, PC Bridge leaves it alone, because only you can sign in. On Windows, Tailscale is also set to stay up when nobody is signed in to Windows.

### Fixed
- **The PC dot flickered red and the speed check failed ("request or response body error").** Before and after every job, the helper listed every file in the shared folder to spot the job's new files, and it did that on its main loop. With a big shared folder (still being synced for the first time), it stopped answering for over a minute. File listing, output copying, cleanup and status checks now run in the background. Dependency and Git folders (`node_modules`, `.git`, `.venv`…) and Syncthing's temporary files are skipped. Files Syncthing brings in from the Mac during a job are no longer mistaken for job results.
- **A job that had already run on the PC could run a second time on the Mac** if bringing a result back failed, or if the connection dropped mid-job. Once the PC accepts a job, PC Bridge never re-runs it. It warns you instead (see the Jobs tab).
- **"program not found on the PC: ffmpeg" (exit code 127) right after setup**, even though FFmpeg was installed. The helper kept the PATH from the moment it started. It now reads Windows' current PATH from the registry for every job and status check, so programs installed later (FFmpeg, Claude Code, Blender…) work straight away, without a restart.
- **The PC helper didn't start after a reboot** if the PC wizard was never closed with **Finish** (common when you pair from the Mac). The helper now starts whenever it's installed.
- Inline scripts (`powershell -Command '…'`, `node -e '…'`, `bash -c '…'`) were sometimes mistaken for file names and rewritten as PC paths.
- The Claude instructions no longer claim a fixed "RTX 3090, 32 GB RAM". They point Claude to `pc_gpu` and `pc_memory` for the real figures.

## [0.1.1] — 2026-11-21

### Fixed
- **Windows: "Set up the worker Claude" reported "The install didn't finish" although Claude Code was installed.** Claude Code's native installer puts `claude.exe` in `%USERPROFILE%\.local\bin`, which usually isn't on PATH. PC Bridge now finds it there, adds that folder to your user PATH automatically (no admin needed, works with spaces in user names), and gives the agent the full path. "Check again" fixes existing installs.
- The PC agent finds Claude Code in `~/.local/bin` even before PATH changes take effect, so worker-Claude jobs and the status screen see it.

## [0.1.0] — 2026-11-21

First public release.

### Added
- **Mac app** (menu bar + window): 8-step setup wizard, then the Status, Jobs, Settings and Help screens, and diagnostics.
- **Windows app** (tray + window): 9-step setup wizard that installs Tailscale, FFmpeg, Python, Syncthing, the agent, and optionally Claude Code, Ollama and ComfyUI. It also sets up Wake-on-LAN, power settings and pairing.
- **PC agent** (FastAPI): streamed `/run` and `/delegate`, FIFO GPU queue, result cache, 14-day cleanup, strict root, pairing, optional allowlist, Syncthing, Ollama and ComfyUI endpoints.
- **Smart, memory-aware router**: compares Mac and PC time (transfer, queue, wake), watches Mac memory pressure, estimates job RAM, and learns from history.
- **14 MCP tools** for Claude Code and Claude Desktop, plus a CLAUDE.md snippet that you preview before it's added.
- **Shims** for ffmpeg/ffprobe/python/blender/comfy, and per-project opt-in shims for npm/pnpm/npx/node/docker.
- Automatic switch from `libx264`/`libx265` to NVENC encoders.
- Mac and PC free RAM side by side in both apps.
- `pc-bridge doctor` health check command.
- CI on Linux, macOS and Windows, and a release pipeline that builds `PC Bridge.dmg` and `PC Bridge Setup.exe`.

### Fixed
- The Tailscale check on the Mac reported "not connected" when the app was opened from Finder. The Tailscale CLI needs `TAILSCALE_BE_CLI=1` when there's no terminal.
- Mac paths are now always built with `/`, including in the Windows build of the shared core.

[Unreleased]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.19...HEAD
[0.1.19]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.18...v0.1.19
[0.1.18]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.17...v0.1.18
[0.1.17]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.16...v0.1.17
[0.1.16]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.15...v0.1.16
[0.1.15]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.14...v0.1.15
[0.1.14]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.13...v0.1.14
[0.1.13]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.12...v0.1.13
[0.1.12]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.11...v0.1.12
[0.1.11]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.10...v0.1.11
[0.1.10]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.9...v0.1.10
[0.1.9]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.8...v0.1.9
[0.1.8]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.7...v0.1.8
[0.1.7]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/walidriachy/pc-gpu-bridge/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/walidriachy/pc-gpu-bridge/releases/tag/v0.1.0
