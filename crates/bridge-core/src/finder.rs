// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Finder Quick Actions: right-click a file → Quick Actions → "Encode on PC", "Upscale on PC" or
//! "Transcribe on PC". Each is an Automator workflow in ~/Library/Services that runs
//! `pc-bridge finder <action> <files…>`; the job goes through the shim engine (sends missing
//! inputs, waits, brings the result back) and lands next to the original, never over a file.

use crate::config::BridgeConfig;
use crate::router::Target;
use crate::shim::{Engine, ShimIo};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Encode,
    Upscale,
    Transcribe,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Encode, Action::Upscale, Action::Transcribe];

    pub fn key(self) -> &'static str {
        match self {
            Action::Encode => "encode",
            Action::Upscale => "upscale",
            Action::Transcribe => "transcribe",
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.key() == s)
    }

    /// The menu item, and the workflow's file name.
    pub fn title(self) -> &'static str {
        match self {
            Action::Encode => "Encode on PC",
            Action::Upscale => "Upscale on PC",
            Action::Transcribe => "Transcribe on PC",
        }
    }

    /// File types Finder offers the action for (UTIs).
    fn send_types(self) -> &'static [&'static str] {
        match self {
            Action::Encode => &["public.movie"],
            Action::Upscale => &["public.image", "public.movie"],
            Action::Transcribe => &["public.audio", "public.movie"],
        }
    }

    /// Marks the workflows PC Bridge wrote, so Remove never deletes someone else's.
    fn bundle_id(self) -> String {
        format!("com.pcbridge.finder.{}", self.key())
    }

    fn accepts(self, kind: MediaKind) -> bool {
        matches!(
            (self, kind),
            (Action::Encode, MediaKind::Video)
                | (Action::Upscale, MediaKind::Video | MediaKind::Image)
                | (Action::Transcribe, MediaKind::Video | MediaKind::Audio)
        )
    }

    fn verb(self) -> &'static str {
        match self {
            Action::Encode => "Encoding",
            Action::Upscale => "Upscaling",
            Action::Transcribe => "Transcribing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

const VIDEO_EXTS: &[&str] =
    &["mp4", "mov", "m4v", "mkv", "avi", "webm", "mts", "m2ts", "mpg", "mpeg", "wmv", "flv", "3gp", "ts"];
// No HEIC: the ffmpeg builds on Windows usually can't read it.
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "bmp", "webp", "gif"];
const AUDIO_EXTS: &[&str] = &["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "aif", "aiff", "wma"];

fn ext_lower(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// What kind of media a file is, from its extension.
pub fn media_kind(path: &Path) -> Option<MediaKind> {
    let ext = ext_lower(path);
    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else if IMAGE_EXTS.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        Some(MediaKind::Audio)
    } else {
        None
    }
}

/// `<dir>/<stem> (<label>).<ext>`, or `(<label> 2)`, `(<label> 3)`… — the first name not taken.
pub fn safe_output(dir: &Path, stem: &str, label: &str, ext: &str, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
    for n in 1u32.. {
        let tag = if n == 1 { label.to_string() } else { format!("{label} {n}") };
        let p = dir.join(format!("{stem} ({tag}).{ext}"));
        if !exists(&p) {
            return p;
        }
    }
    unreachable!("u32 names run out")
}

/// The command for one file, and where its result goes.
#[derive(Debug, Clone, PartialEq)]
pub struct FinderJob {
    pub tool: String,
    pub args: Vec<String>,
    /// The finished file, next to the original.
    pub output: PathBuf,
    /// Transcribe: Whisper names its file after the input, so it writes into this scratch folder
    /// and the result is then moved to `output`.
    pub scratch: Option<PathBuf>,
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Plan the job for `input`. `exists` is injected so tests don't touch the disk.
pub fn plan_job(
    action: Action,
    input: &Path,
    exists: &dyn Fn(&Path) -> bool,
    scratch_tag: &str,
) -> Result<FinderJob, String> {
    let name = input.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let kind = media_kind(input).filter(|k| action.accepts(*k)).ok_or_else(|| {
        let what = match action {
            Action::Encode => "a video",
            Action::Upscale => "an image or a video",
            Action::Transcribe => "an audio file or a video",
        };
        format!("“{name}” isn't {what}, so it was skipped")
    })?;
    let dir = input.parent().unwrap_or(Path::new("/"));
    let stem = input.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let ext = ext_lower(input);
    let inp = input.display().to_string();
    // -n: never overwrite, even if a file with the chosen name appears meanwhile.
    let head = s(&["-hide_banner", "-nostdin", "-n", "-i", &inp]);
    match action {
        Action::Encode => {
            let out = safe_output(dir, &stem, "PC", "mp4", exists);
            let mut args = head;
            args.extend(s(&[
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p5",
                "-rc",
                "vbr",
                "-cq",
                "23",
                "-b:v",
                "0",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
            ]));
            args.push(out.display().to_string());
            Ok(FinderJob { tool: "ffmpeg".into(), args, output: out, scratch: None })
        }
        Action::Upscale => {
            let scale = "scale=iw*2:ih*2:flags=lanczos";
            let mut args = head;
            let out = if kind == MediaKind::Image {
                let out = safe_output(dir, &stem, "2x", &ext, exists);
                args.extend(s(&["-vf", scale]));
                match ext.as_str() {
                    "gif" => {} // keep every frame of an animation
                    "jpg" | "jpeg" => args.extend(s(&["-frames:v", "1", "-q:v", "2"])),
                    _ => args.extend(s(&["-frames:v", "1"])),
                }
                out
            } else {
                // NVENC H.264 fits these containers; anything else becomes an .mp4.
                let keep = matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "mkv");
                let out = safe_output(dir, &stem, "2x", if keep { &ext } else { "mp4" }, exists);
                args.extend(s(&[
                    "-vf",
                    scale,
                    "-c:v",
                    "h264_nvenc",
                    "-preset",
                    "p5",
                    "-rc",
                    "vbr",
                    "-cq",
                    "20",
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "yuv420p",
                ]));
                // The same container takes the sound as it is; a new one gets AAC.
                args.extend(if keep { s(&["-c:a", "copy"]) } else { s(&["-c:a", "aac", "-b:a", "192k"]) });
                out
            };
            args.push(out.display().to_string());
            Ok(FinderJob { tool: "ffmpeg".into(), args, output: out, scratch: None })
        }
        Action::Transcribe => {
            let out = safe_output(dir, &stem, "transcript", "txt", exists);
            let scratch = dir.join(format!(".pcbridge-transcribe-{scratch_tag}"));
            let args = vec![
                "-m".into(),
                "whisper".into(),
                inp,
                "--model".into(),
                "turbo".into(),
                "--output_format".into(),
                "txt".into(),
                "--output_dir".into(),
                scratch.display().to_string(),
                "--verbose".into(),
                "False".into(),
            ];
            Ok(FinderJob { tool: "python".into(), args, output: out, scratch: Some(scratch) })
        }
    }
}

// ------------------------------------------------------------------ workflow bundles

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Single-quote a word for sh/bash: `it's` → `'it'\''s'`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The shell script the workflow runs (Finder passes the selected files as arguments).
pub fn script(action: Action, exe: &Path) -> String {
    format!("exec {} finder {} \"$@\"\n", sh_quote(&exe.display().to_string()), action.key())
}

pub fn info_plist(action: Action) -> String {
    let types: String = action.send_types().iter().map(|t| format!("\t\t\t\t<string>{t}</string>\n")).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>{id}</string>
	<key>CFBundleName</key>
	<string>{title}</string>
	<key>NSServices</key>
	<array>
		<dict>
			<key>NSBackgroundColorName</key>
			<string>background</string>
			<key>NSIconName</key>
			<string>NSActionTemplate</string>
			<key>NSMenuItem</key>
			<dict>
				<key>default</key>
				<string>{title}</string>
			</dict>
			<key>NSMessage</key>
			<string>runWorkflowAsService</string>
			<key>NSRequiredContext</key>
			<dict>
				<key>NSApplicationIdentifier</key>
				<string>com.apple.finder</string>
			</dict>
			<key>NSSendFileTypes</key>
			<array>
{types}			</array>
		</dict>
	</array>
</dict>
</plist>
"#,
        id = action.bundle_id(),
        title = xml_escape(action.title()),
    )
}

/// One "Run Shell Script" action, files passed as arguments (`inputMethod` 1), output ignored.
pub fn document_wflow(action: Action, exe: &Path) -> String {
    let n = match action {
        Action::Encode => 1,
        Action::Upscale => 2,
        Action::Transcribe => 3,
    };
    let uuid = |k: u32| format!("6C1D5E0{n}-0000-4000-8000-00000000000{k}");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AMApplicationBuild</key>
	<string>534</string>
	<key>AMApplicationVersion</key>
	<string>2.10</string>
	<key>AMDocumentVersion</key>
	<string>2</string>
	<key>actions</key>
	<array>
		<dict>
			<key>action</key>
			<dict>
				<key>AMAccepts</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Optional</key>
					<true/>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>AMActionVersion</key>
				<string>2.0.3</string>
				<key>AMApplication</key>
				<array>
					<string>Automator</string>
				</array>
				<key>AMParameterProperties</key>
				<dict>
					<key>COMMAND_STRING</key>
					<dict/>
					<key>CheckedForUserDefaultShell</key>
					<dict/>
					<key>inputMethod</key>
					<dict/>
					<key>shell</key>
					<dict/>
					<key>source</key>
					<dict/>
				</dict>
				<key>AMProvides</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>ActionBundlePath</key>
				<string>/System/Library/Automator/Run Shell Script.action</string>
				<key>ActionName</key>
				<string>Run Shell Script</string>
				<key>ActionParameters</key>
				<dict>
					<key>COMMAND_STRING</key>
					<string>{cmd}</string>
					<key>CheckedForUserDefaultShell</key>
					<true/>
					<key>inputMethod</key>
					<integer>1</integer>
					<key>shell</key>
					<string>/bin/bash</string>
					<key>source</key>
					<string></string>
				</dict>
				<key>BundleIdentifier</key>
				<string>com.apple.RunShellScript</string>
				<key>CFBundleVersion</key>
				<string>2.0.3</string>
				<key>CanShowSelectedItemsWhenRun</key>
				<false/>
				<key>CanShowWhenRun</key>
				<true/>
				<key>Category</key>
				<array>
					<string>AMCategoryUtilities</string>
				</array>
				<key>Class Name</key>
				<string>RunShellScriptAction</string>
				<key>InputUUID</key>
				<string>{in_uuid}</string>
				<key>Keywords</key>
				<array>
					<string>Shell</string>
					<string>Script</string>
				</array>
				<key>OutputUUID</key>
				<string>{out_uuid}</string>
				<key>UUID</key>
				<string>{uuid}</string>
				<key>UnlocalizedApplications</key>
				<array>
					<string>Automator</string>
				</array>
				<key>isViewVisible</key>
				<integer>1</integer>
				<key>location</key>
				<string>309.000000:305.000000</string>
			</dict>
			<key>isViewVisible</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>connectors</key>
	<dict/>
	<key>workflowMetaData</key>
	<dict>
		<key>applicationBundleIDsByPath</key>
		<dict/>
		<key>applicationPaths</key>
		<array/>
		<key>inputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>outputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>presentationMode</key>
		<integer>15</integer>
		<key>processesInput</key>
		<false/>
		<key>serviceApplicationBundleID</key>
		<string>com.apple.finder</string>
		<key>serviceInputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>serviceOutputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>serviceProcessesInput</key>
		<false/>
		<key>systemImageName</key>
		<string>NSActionTemplate</string>
		<key>useAutomaticInputType</key>
		<false/>
		<key>workflowTypeIdentifier</key>
		<string>com.apple.Automator.servicesMenu</string>
	</dict>
</dict>
</plist>
"#,
        cmd = xml_escape(&script(action, exe)),
        in_uuid = uuid(1),
        out_uuid = uuid(2),
        uuid = uuid(3),
    )
}

/// ~/Library/Services
pub fn services_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")).join("Library/Services")
}

fn bundle_path(dir: &Path, action: Action) -> PathBuf {
    dir.join(format!("{}.workflow", action.title()))
}

/// A workflow at this action's path that PC Bridge wrote (not one the user made with that name).
fn ours(dir: &Path, action: Action) -> bool {
    std::fs::read_to_string(bundle_path(dir, action).join("Contents/Info.plist"))
        .is_ok_and(|s| s.contains(&format!("<string>{}</string>", action.bundle_id())))
}

/// Whether all three Quick Actions are in `dir`.
pub fn installed(dir: &Path) -> bool {
    Action::ALL.into_iter().all(|a| ours(dir, a))
}

/// Write (or refresh) the three workflows. A workflow of the same name that PC Bridge didn't
/// write is left alone and reported.
pub fn install(dir: &Path, exe: &Path) -> Result<Vec<PathBuf>, String> {
    let mut done = vec![];
    for a in Action::ALL {
        let bundle = bundle_path(dir, a);
        if bundle.exists() && !ours(dir, a) {
            return Err(format!(
                "There's already a Quick Action called “{}” that PC Bridge didn't make, so it was left as it is.",
                a.title()
            ));
        }
        let contents = bundle.join("Contents");
        std::fs::create_dir_all(&contents).map_err(|e| format!("couldn't create {}: {e}", contents.display()))?;
        std::fs::write(contents.join("Info.plist"), info_plist(a)).map_err(|e| e.to_string())?;
        std::fs::write(contents.join("document.wflow"), document_wflow(a, exe)).map_err(|e| e.to_string())?;
        done.push(bundle);
    }
    refresh_services_menu(dir);
    Ok(done)
}

/// A test build run from the source tree (`target/debug`): it must never repoint the installed
/// Quick Actions at itself.
pub fn is_dev_build(exe: &Path) -> bool {
    let comps: Vec<_> = exe.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    comps.windows(2).any(|w| w[0] == "target" && w[1] == "debug")
}

/// On app start: PC Bridge's own workflows that run a different program than `exe` (the app was
/// moved or reinstalled elsewhere) are rewritten to run `exe`. Workflows PC Bridge didn't write
/// are never touched. Returns the workflows that were rewritten.
pub fn repoint(dir: &Path, exe: &Path) -> Result<Vec<PathBuf>, String> {
    // macOS runs a downloaded app from a temporary copy until it's moved: never point there.
    if is_dev_build(exe) || exe.to_string_lossy().contains("/AppTranslocation/") {
        return Ok(vec![]);
    }
    let want_line = |a: Action| xml_escape(&script(a, exe));
    let mut done = vec![];
    for a in Action::ALL {
        if !ours(dir, a) {
            continue;
        }
        let wflow = bundle_path(dir, a).join("Contents/document.wflow");
        let current = std::fs::read_to_string(&wflow).unwrap_or_default();
        if current.contains(&want_line(a)) {
            continue;
        }
        std::fs::write(&wflow, document_wflow(a, exe))
            .map_err(|e| format!("couldn't update {}: {e}", wflow.display()))?;
        done.push(bundle_path(dir, a));
    }
    if !done.is_empty() {
        refresh_services_menu(dir);
    }
    Ok(done)
}

/// Remove only the workflows PC Bridge wrote.
pub fn uninstall(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut removed = vec![];
    for a in Action::ALL {
        if ours(dir, a) {
            let bundle = bundle_path(dir, a);
            std::fs::remove_dir_all(&bundle).map_err(|e| format!("couldn't remove {}: {e}", bundle.display()))?;
            removed.push(bundle);
        }
    }
    refresh_services_menu(dir);
    Ok(removed)
}

/// Ask macOS to re-read ~/Library/Services, so the menu changes without logging out.
fn refresh_services_menu(dir: &Path) {
    #[cfg(target_os = "macos")]
    if dir == services_dir() {
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs").arg("-update").status();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = dir;
}

// ------------------------------------------------------------------ running from Finder

/// Shim output for a Finder run: nobody reads the terminal, so keep the error tail for the
/// notification and pass real notices on.
#[derive(Default)]
struct FinderIo {
    tail: String,
}

impl ShimIo for FinderIo {
    fn out(&mut self, _s: &str) {}
    fn err(&mut self, s: &str) {
        self.tail.push_str(s);
        if self.tail.len() > 8_192 {
            let cut = self.tail.len() - 4_096;
            let cut = (cut..self.tail.len()).find(|i| self.tail.is_char_boundary(*i)).unwrap_or(0);
            self.tail.drain(..cut);
        }
    }
    // Fallback notices speak of "ran on the Mac instead", which a Finder action never does: its
    // own start/done/failed notifications say what happened.
    fn notify(&mut self, s: &str) {
        self.err(&format!("{s}\n"));
    }
}

/// The last meaningful line of a job's error output, for a notification.
pub fn last_error_line(tail: &str) -> String {
    let line = tail.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("[PC Bridge]"));
    line.unwrap_or("").chars().take(160).collect()
}

/// Whisper as the PC's /status reports it: `Some(true/false)`, or `None` from an older helper.
pub fn whisper_on_pc(status: &serde_json::Value) -> Option<bool> {
    status.get("tools")?.get("whisper")?.as_bool()
}

/// `pc-bridge finder <action> <files…>`. Returns the exit code.
pub fn run_cli(action: &str, files: &[String]) -> i32 {
    let Some(action) = Action::parse(action) else {
        eprintln!("usage: pc-bridge finder encode|upscale|transcribe <files…>");
        return 2;
    };
    let mut cfg = BridgeConfig::load();
    // This sends its own "done" notice for every file, however long it took.
    cfg.notify_on_finish = false;
    let notify = crate::notify::send;
    if !cfg.is_paired() {
        notify("PC Bridge", "This Mac isn't paired with a PC yet. Open PC Bridge to set it up.");
        return 3;
    }
    let engine = Engine::from_config(cfg);
    let mapper = engine.mapper();
    let mut failed = 0;
    let mut whisper_checked = false;
    for f in files {
        let input = crate::paths::normalize(Path::new(f));
        let name = input.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.clone());
        if !input.is_file() {
            notify(action.title(), &format!("“{name}” isn't a file, so it was skipped."));
            failed += 1;
            continue;
        }
        if mapper.mac_to_rel(&input).is_none() {
            notify(
                "Move it into a shared folder first",
                &format!(
                    "“{name}” isn't in a folder shared with the PC, so the PC can't reach it. Move it into a shared folder (PC Bridge → Settings → Shared folders), then try again."
                ),
            );
            failed += 1;
            continue;
        }
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let tag = format!("{}-{secs}", std::process::id());
        let job = match plan_job(action, &input, &|p| p.exists(), &tag) {
            Ok(j) => j,
            Err(why) => {
                notify(action.title(), &why);
                failed += 1;
                continue;
            }
        };
        if action == Action::Transcribe && !whisper_checked {
            let mut io = FinderIo::default();
            let status = match engine.ensure_awake(&mut io) {
                Ok((s, _)) => s,
                Err(problem) => {
                    notify(action.title(), &format!("{problem}. Nothing was sent."));
                    return 3;
                }
            };
            match whisper_on_pc(&status) {
                Some(true) => whisper_checked = true,
                Some(false) => {
                    notify(
                        "Whisper isn't on the PC",
                        "Transcribe needs Whisper (speech to text) on the PC. Install it from PC Bridge on the PC: Settings → Programs → Whisper. Nothing was sent.",
                    );
                    return 4;
                }
                None => {
                    notify(
                        "Whisper isn't on the PC",
                        "The PC's helper doesn't report Whisper yet. Update PC Bridge on the PC, install Whisper from its Settings → Programs, then try again. Nothing was sent.",
                    );
                    return 4;
                }
            }
        }
        notify(action.title(), &format!("{} “{name}” on the PC…", action.verb()));
        let mut io = FinderIo::default();
        let cwd = input.parent().unwrap_or(Path::new("/")).to_path_buf();
        let r = engine.run(&job.tool, &job.args, &cwd, Some(Target::Pc), &mut io);
        let result = if r.exit_code != 0 {
            // The tool's own last error line says most; when it printed nothing, PC Bridge's reason.
            // (A Finder action never falls back to the Mac, so that wording is dropped.)
            let honest = |s: &str| s.replace(", so this ran on the Mac instead", "");
            let line = last_error_line(&honest(&io.tail));
            Err(if line.is_empty() { last_error_line(&honest(&r.reason)) } else { line })
        } else {
            finish(&job, &input)
        };
        if let Some(scratch) = &job.scratch {
            let _ = std::fs::remove_dir_all(scratch);
        }
        let out_name = job.output.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match result {
            Ok(()) => notify(action.title(), &format!("Done: “{out_name}” is next to the original.")),
            Err(why) => {
                failed += 1;
                let why = if why.is_empty() { "the PC job stopped with an error".to_string() } else { why };
                notify(&format!("{} failed", action.title()), &format!("“{name}”: {why}"));
            }
        }
    }
    if failed > 0 {
        1
    } else {
        0
    }
}

/// After a successful job: the result must be on the Mac (Transcribe: move it out of the scratch folder).
fn finish(job: &FinderJob, input: &Path) -> Result<(), String> {
    let Some(scratch) = &job.scratch else {
        return if job.output.is_file() {
            Ok(())
        } else {
            Err("it finished, but the result hasn't reached the Mac yet. It will appear next to the original once the folder copy catches up.".into())
        };
    };
    let stem = input.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let made = scratch.join(format!("{stem}.txt"));
    // Wait a little for the folder copy if the job's own pull missed it.
    for _ in 0..30 {
        if made.is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if !made.is_file() {
        return Err("Whisper finished, but its transcript didn't reach the Mac".into());
    }
    // The name was free when planned; pick again in case something took it meanwhile.
    let dir = input.parent().unwrap_or(Path::new("/"));
    let out = if job.output.exists() {
        safe_output(dir, &stem, "transcript", "txt", &|p| p.exists())
    } else {
        job.output.clone()
    };
    std::fs::rename(&made, &out).map_err(|e| format!("couldn't move the transcript next to the original ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn taken(names: &[&str]) -> impl Fn(&Path) -> bool {
        let set: HashSet<PathBuf> = names.iter().map(PathBuf::from).collect();
        move |p: &Path| set.contains(p)
    }

    #[test]
    fn safe_output_never_reuses_a_taken_name() {
        let d = Path::new("/v");
        assert_eq!(safe_output(d, "clip", "PC", "mp4", &taken(&[])), PathBuf::from("/v/clip (PC).mp4"));
        assert_eq!(
            safe_output(d, "clip", "PC", "mp4", &taken(&["/v/clip (PC).mp4"])),
            PathBuf::from("/v/clip (PC 2).mp4")
        );
        assert_eq!(
            safe_output(d, "clip", "PC", "mp4", &taken(&["/v/clip (PC).mp4", "/v/clip (PC 2).mp4"])),
            PathBuf::from("/v/clip (PC 3).mp4")
        );
        assert_eq!(safe_output(d, "a b", "2x", "png", &taken(&[])), PathBuf::from("/v/a b (2x).png"));
    }

    #[test]
    fn encode_uses_nvenc_and_never_overwrites() {
        let j = plan_job(Action::Encode, Path::new("/v/Trip.MOV"), &taken(&["/v/Trip (PC).mp4"]), "t").unwrap();
        assert_eq!(j.tool, "ffmpeg");
        assert_eq!(j.output, PathBuf::from("/v/Trip (PC 2).mp4"));
        // Compared as paths: Windows joins with `\`, the Mac with `/`.
        assert_eq!(PathBuf::from(j.args.last().unwrap()), j.output);
        assert!(j.args.contains(&"-n".to_string()) && !j.args.contains(&"-y".to_string()));
        let i = j.args.iter().position(|a| a == "-c:v").unwrap();
        assert_eq!(j.args[i + 1], "h264_nvenc");
        assert!(plan_job(Action::Encode, Path::new("/v/song.mp3"), &taken(&[]), "t").is_err());
    }

    #[test]
    fn upscale_is_a_2x_lanczos_resize_with_honest_names() {
        let j = plan_job(Action::Upscale, Path::new("/v/cat.png"), &taken(&[]), "t").unwrap();
        assert_eq!(j.output, PathBuf::from("/v/cat (2x).png"));
        assert!(j.args.contains(&"scale=iw*2:ih*2:flags=lanczos".to_string()));
        let v = plan_job(Action::Upscale, Path::new("/v/old.avi"), &taken(&[]), "t").unwrap();
        assert_eq!(v.output, PathBuf::from("/v/old (2x).mp4"));
        assert!(v.args.contains(&"h264_nvenc".to_string()));
        let m = plan_job(Action::Upscale, Path::new("/v/new.mov"), &taken(&[]), "t").unwrap();
        assert_eq!(m.output, PathBuf::from("/v/new (2x).mov"));
        assert!(plan_job(Action::Upscale, Path::new("/v/a.wav"), &taken(&[]), "t").is_err());
    }

    #[test]
    fn transcribe_writes_to_a_scratch_folder_then_a_safe_name() {
        let j =
            plan_job(Action::Transcribe, Path::new("/v/talk.m4a"), &taken(&["/v/talk (transcript).txt"]), "9").unwrap();
        assert_eq!(j.tool, "python");
        assert_eq!(&j.args[..3], &["-m", "whisper", "/v/talk.m4a"]);
        assert_eq!(j.scratch, Some(PathBuf::from("/v/.pcbridge-transcribe-9")));
        assert_eq!(j.output, PathBuf::from("/v/talk (transcript 2).txt"));
        assert!(plan_job(Action::Transcribe, Path::new("/v/a.png"), &taken(&[]), "t").is_err());
    }

    #[test]
    fn whisper_status_reads_old_and_new_helpers() {
        assert_eq!(whisper_on_pc(&serde_json::json!({"tools": {"whisper": true}})), Some(true));
        assert_eq!(whisper_on_pc(&serde_json::json!({"tools": {"whisper": false}})), Some(false));
        assert_eq!(whisper_on_pc(&serde_json::json!({"tools": {"ffmpeg": true}})), None);
        assert_eq!(whisper_on_pc(&serde_json::json!({})), None);
    }

    #[test]
    fn error_line_skips_pc_bridge_chatter() {
        assert_eq!(
            last_error_line("x\nUnknown encoder 'h264_nvenc'\n[PC Bridge] ran\n\n"),
            "Unknown encoder 'h264_nvenc'"
        );
        assert_eq!(last_error_line(""), "");
    }

    #[test]
    fn script_quotes_the_app_path() {
        let exe = Path::new("/Applications/PC Bridge's.app/Contents/MacOS/pc-bridge");
        assert_eq!(
            script(Action::Encode, exe),
            "exec '/Applications/PC Bridge'\\''s.app/Contents/MacOS/pc-bridge' finder encode \"$@\"\n"
        );
    }

    #[test]
    fn install_and_remove_only_touch_our_workflows() {
        let dir = tempfile::tempdir().unwrap();
        let exe = Path::new("/Applications/PC Bridge.app/Contents/MacOS/pc-bridge");
        assert!(!installed(dir.path()));
        install(dir.path(), exe).unwrap();
        assert!(installed(dir.path()));
        // Running it again refreshes, it doesn't fail.
        install(dir.path(), exe).unwrap();
        // Someone else's workflow is never removed.
        let other = dir.path().join("Mine.workflow/Contents");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("Info.plist"), "<plist/>").unwrap();
        assert_eq!(uninstall(dir.path()).unwrap().len(), 3);
        assert!(!installed(dir.path()));
        assert!(dir.path().join("Mine.workflow").exists());
        // A same-named workflow PC Bridge didn't write blocks install instead of being replaced.
        let clash = dir.path().join("Encode on PC.workflow/Contents");
        std::fs::create_dir_all(&clash).unwrap();
        std::fs::write(clash.join("Info.plist"), "<plist/>").unwrap();
        assert!(install(dir.path(), exe).is_err());
        assert_eq!(std::fs::read_to_string(clash.join("Info.plist")).unwrap(), "<plist/>");
    }

    #[test]
    fn repoint_follows_the_app_and_skips_dev_builds_and_other_workflows() {
        let dir = tempfile::tempdir().unwrap();
        let old = Path::new("/Users/me/Downloads/PC Bridge.app/Contents/MacOS/pc-bridge");
        let new = Path::new("/Applications/PC Bridge.app/Contents/MacOS/pc-bridge");
        // Nothing installed: nothing to do.
        assert!(repoint(dir.path(), new).unwrap().is_empty());
        install(dir.path(), old).unwrap();
        // Someone else's workflow with our script inside is left alone.
        let other = dir.path().join("Mine.workflow/Contents");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("document.wflow"), document_wflow(Action::Encode, old)).unwrap();
        // A test build never repoints the installed ones.
        let dev = Path::new("/src/pc-gpu-bridge/target/debug/pc-bridge");
        assert!(is_dev_build(dev));
        assert!(!is_dev_build(new));
        assert!(repoint(dir.path(), dev).unwrap().is_empty());
        let wflow =
            |a: Action| std::fs::read_to_string(bundle_path(dir.path(), a).join("Contents/document.wflow")).unwrap();
        assert!(wflow(Action::Encode).contains(&xml_escape(&script(Action::Encode, old))));
        // The real app at a new place: all three follow it, once.
        assert_eq!(repoint(dir.path(), new).unwrap().len(), 3);
        for a in Action::ALL {
            assert!(wflow(a).contains(&xml_escape(&script(a, new))));
        }
        assert!(repoint(dir.path(), new).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(other.join("document.wflow")).unwrap(), document_wflow(Action::Encode, old));
    }

    /// The generated XML is a valid property list, and the shell script survives the round trip
    /// through it (a path with a space, a quote and an ampersand).
    #[cfg(target_os = "macos")]
    #[test]
    fn workflow_xml_passes_plutil() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let exe = Path::new("/Users/me/A & B's/PC Bridge.app/Contents/MacOS/pc-bridge");
        install(dir.path(), exe).unwrap();
        for a in Action::ALL {
            let c = bundle_path(dir.path(), a).join("Contents");
            for f in ["Info.plist", "document.wflow"] {
                let out = Command::new("plutil").arg("-lint").arg(c.join(f)).output().unwrap();
                assert!(out.status.success(), "{f} of {}: {}", a.title(), String::from_utf8_lossy(&out.stdout));
            }
            let cmd = Command::new("plutil")
                .args(["-extract", "actions.0.action.ActionParameters.COMMAND_STRING", "raw", "-o", "-"])
                .arg(c.join("document.wflow"))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&cmd.stdout).trim_end(), script(a, exe).trim_end());
            let title = Command::new("plutil")
                .args(["-extract", "NSServices.0.NSMenuItem.default", "raw", "-o", "-"])
                .arg(c.join("Info.plist"))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&title.stdout).trim(), a.title());
        }
        // And the script, run by bash, really passes the quoted path and the files through.
        let s = script(Action::Upscale, Path::new("/bin/echo")).replace("exec ", "");
        let out = Command::new("/bin/bash").args(["-c", &s, "x", "/v/a b.png"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "finder upscale /v/a b.png\n");
    }
}
