// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Commands used by the Mac app (and shared commands such as status, jobs and diagnostics).

use crate::state::AppState;
use crate::util::{blocking, run, which};
use bridge_core::claude_config as cc;
use bridge_core::client::AgentClient;
use bridge_core::config::{home_dir, BridgeConfig, ExtraPc, SharedFolder};
use bridge_core::memory;
use bridge_core::paths::PathMapper;
use bridge_core::router::Target;
use bridge_core::shim::{Capture, Engine};
use bridge_core::{copywatch, detect, gpuwarn, secrets, syncthing, winnames};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tauri::State;

/// Set when this app run refreshed or installed Claude's setup; `None` otherwise.
static WHATS_NEW: Mutex<Option<Value>> = Mutex::new(None);
/// When Claude's setup last changed during this app run: sessions opened before it are stale.
static CLAUDE_SETUP_AT: Mutex<Option<SystemTime>> = Mutex::new(None);

fn client(cfg: &BridgeConfig) -> Option<AgentClient> {
    cfg.is_paired().then(|| AgentClient::new(cfg.base_url(), secrets::get_token()))
}

fn user_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "pc-bridge".into())
}

#[tauri::command]
pub fn app_info() -> Value {
    json!({
        "platform": if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" },
        "version": env!("CARGO_PKG_VERSION"),
        "binary": exe_path(),
    })
}

#[tauri::command]
pub fn get_config() -> BridgeConfig {
    BridgeConfig::load()
}

#[tauri::command]
pub fn save_config(cfg: BridgeConfig) -> Result<(), String> {
    // Extra PCs are changed only by their own commands, so a page holding an older copy of the
    // settings can never drop one. (With one PC both lists are empty: nothing changes.)
    let mut cfg = cfg;
    cfg.extra_pcs = BridgeConfig::load().extra_pcs;
    cfg.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_redirect(enabled: bool, app: tauri::AppHandle) -> Result<(), String> {
    let mut cfg = BridgeConfig::load();
    cfg.redirect_enabled = enabled;
    cfg.save().map_err(|e| e.to_string())?;
    crate::tray::refresh_pause_item(&app, enabled);
    Ok(())
}

/// The Auto / PC / Mac switch, stored as the two settings the job runner reads.
pub fn route_mode(cfg: &BridgeConfig) -> &'static str {
    match (cfg.redirect_enabled, cfg.always_pc) {
        (false, _) => "mac",
        (true, true) => "pc",
        (true, false) => "auto",
    }
}

#[tauri::command]
pub fn set_route(mode: String, app: tauri::AppHandle) -> Result<(), String> {
    let mut cfg = BridgeConfig::load();
    (cfg.redirect_enabled, cfg.always_pc) = match mode.as_str() {
        "auto" => (true, false),
        "pc" => (true, true),
        "mac" => (false, false),
        other => return Err(format!("Unknown route {other}")),
    };
    cfg.save().map_err(|e| e.to_string())?;
    crate::tray::refresh_pause_item(&app, cfg.redirect_enabled);
    Ok(())
}

/// This Mac's chip, e.g. "M1 Pro" (empty when unknown). Read once per app run.
fn mac_chip() -> String {
    static CHIP: Mutex<Option<String>> = Mutex::new(None);
    let mut c = CHIP.lock().unwrap();
    c.get_or_insert_with(|| {
        let o = run("sysctl", &["-n", "machdep.cpu.brand_string"]);
        o.stdout.trim().trim_start_matches("Apple ").to_string()
    })
    .clone()
}

/// "wifi", "ethernet" or "unknown", checked at most once a minute (it runs two small commands).
fn link_kind() -> String {
    static KIND: Mutex<Option<(std::time::Instant, String)>> = Mutex::new(None);
    let mut k = KIND.lock().unwrap();
    if let Some((at, kind)) = k.as_ref() {
        if at.elapsed() < Duration::from_secs(60) {
            return kind.clone();
        }
    }
    let kind = default_interface_kind().0;
    *k = Some((std::time::Instant::now(), kind.clone()));
    kind
}

// ---------------------------------------------------------------- Install location (Gatekeeper)

/// Where the Mac app should live. Updates, the Claude connection and the helper commands use this path.
pub const APPLICATIONS_APP: &str = "/Applications/PC Bridge.app";

/// What to do about where the Mac app is running from.
///
/// When a downloaded app is opened while it still carries the "downloaded from the internet" mark
/// (`com.apple.quarantine`), macOS runs a read-only copy from a random hidden folder
/// (".../AppTranslocation/..."). Updates can't replace that copy and the paths given to Claude stop
/// working, so PC Bridge moves itself back to Applications.
#[derive(Debug, PartialEq, Eq)]
pub enum InstallFix {
    Nothing,
    /// Running from Applications, but the download mark is still on it: remove the mark.
    ClearQuarantine,
    /// Running from the hidden read-only copy and PC Bridge is in Applications: remove the mark from
    /// the Applications copy, open that one and quit this one.
    RelaunchFromApplications,
    /// PC Bridge isn't in Applications: ask the user to drag it there.
    AskToMove,
}

/// Decide what to do from the running program's path, whether `/Applications/PC Bridge.app` carries
/// the download mark, whether `/Applications/PC Bridge.app` exists, and whether it is this same
/// version. No side effects.
pub fn install_fix(
    exe: &str,
    has_quarantine: bool,
    applications_copy_exists: bool,
    applications_is_this_version: bool,
) -> InstallFix {
    if cc::is_translocated(exe) {
        // The user already said "Open" in the macOS security prompt for this version, so removing
        // the mark from the same version in Applications is safe. A different (older) version
        // there, for example when the new download was opened straight from the .dmg: ask the
        // user to drag this one into Applications instead of starting the old one.
        return if applications_copy_exists && applications_is_this_version {
            InstallFix::RelaunchFromApplications
        } else {
            InstallFix::AskToMove
        };
    }
    if exe.starts_with(&format!("{APPLICATIONS_APP}/")) {
        return if has_quarantine { InstallFix::ClearQuarantine } else { InstallFix::Nothing };
    }
    if in_an_applications_folder(exe) {
        // Another copy in /Applications or ~/Applications: updates work there, leave it alone.
        return InstallFix::Nothing;
    }
    // Downloads, Desktop, the opened .dmg (/Volumes/...), ...
    InstallFix::AskToMove
}

fn in_an_applications_folder(exe: &str) -> bool {
    if exe.starts_with("/Applications/") {
        return true;
    }
    // ~/Applications/...: /Users/<name>/Applications/...
    let mut parts = exe.trim_start_matches('/').split('/');
    parts.next() == Some("Users") && parts.next().is_some() && parts.next() == Some("Applications")
}

/// Shown when PC Bridge isn't in Applications.
pub const MOVE_TO_APPLICATIONS_MSG: &str = "PC Bridge needs to be in your Applications folder.\n\n\
1. Quit PC Bridge (click the dot in the menu bar, then “Quit PC Bridge”).\n\
2. Open the file you downloaded (PC Bridge.dmg) and drag PC Bridge onto the Applications folder \
(if your Mac asks, choose “Replace”).\n\
3. Open PC Bridge from Applications.\n\n\
This lets PC Bridge update itself and lets Claude find it.";

/// Shown when PC Bridge couldn't move itself back to Applications.
pub const REOPEN_FROM_APPLICATIONS_MSG: &str =
    "PC Bridge couldn't finish setting itself up in your Applications folder.\n\n\
Please quit PC Bridge (menu bar dot → “Quit PC Bridge”) and open it again from Applications. \
If this message comes back, drag PC Bridge from Applications to the Trash, then drag it into \
Applications again from the file you downloaded (PC Bridge.dmg).";

/// `CFBundleShortVersionString` from an app's `Info.plist` (XML, as Tauri writes it).
pub fn plist_version(plist: &str) -> Option<String> {
    let after = &plist[plist.find("<key>CFBundleShortVersionString</key>")?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    Some(after[start..start + end].trim().to_string())
}

/// Whether the app in Applications is this same version (an unreadable one counts as different).
fn applications_is_this_version(bundle: &Path) -> bool {
    std::fs::read_to_string(bundle.join("Contents/Info.plist"))
        .ok()
        .and_then(|s| plist_version(&s))
        .is_some_and(|v| v == env!("CARGO_PKG_VERSION"))
}

/// Claude's connection and the helper commands may still point at the hidden temporary copy that
/// 0.1.2 ran from (it vanishes at the next restart): point them at this copy again.
fn repair_claude_paths() {
    let exe = exe_path();
    if !cc::is_translocated(&exe) {
        let _ = cc::repair_translocated(&user_home(), &home_dir().join("bin"), &exe, detect::SHIM_TOOLS);
    }
}

fn has_quarantine(bundle: &Path) -> bool {
    bundle.exists() && run("/usr/bin/xattr", &["-p", "com.apple.quarantine", &bundle.display().to_string()]).ok()
}

fn clear_quarantine(bundle: &Path) {
    let _ = run("/usr/bin/xattr", &["-dr", "com.apple.quarantine", &bundle.display().to_string()]);
}

fn ask_to_move(app: &tauri::AppHandle, msg: &str) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    app.dialog()
        .message(msg)
        .title("Move PC Bridge to Applications")
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom("Open Applications folder".into(), "Later".into()))
        .show(|open| {
            if open {
                let _ = run("open", &["/Applications"]);
            }
        });
}

/// Mac release builds only: make sure PC Bridge runs from `/Applications/PC Bridge.app`.
/// Called first thing at startup. May quit this process (after starting the Applications copy).
pub fn heal_install_location(app: &tauri::AppHandle, minimized: bool) {
    if !cfg!(target_os = "macos") || cfg!(debug_assertions) {
        return;
    }
    let target = Path::new(APPLICATIONS_APP);
    let same = applications_is_this_version(target);
    match install_fix(&exe_path(), has_quarantine(target), target.exists(), same) {
        InstallFix::Nothing => repair_claude_paths(),
        InstallFix::ClearQuarantine => {
            clear_quarantine(target);
            repair_claude_paths();
        }
        InstallFix::RelaunchFromApplications => {
            clear_quarantine(target);
            if has_quarantine(target) {
                // Opening it again would land in the hidden copy again (and loop): explain instead.
                ask_to_move(app, REOPEN_FROM_APPLICATIONS_MSG);
                return;
            }
            // Wait a moment so this copy has quit before the Applications copy starts (only one
            // PC Bridge can run at a time).
            let script = if minimized {
                "sleep 1; exec /usr/bin/open -n \"$0\" --args --minimized"
            } else {
                "sleep 1; exec /usr/bin/open -n \"$0\""
            };
            if crate::util::command("/bin/sh").args(["-c", script, APPLICATIONS_APP]).spawn().is_ok() {
                std::process::exit(0);
            }
            ask_to_move(app, REOPEN_FROM_APPLICATIONS_MSG);
        }
        InstallFix::AskToMove => ask_to_move(app, MOVE_TO_APPLICATIONS_MSG),
    }
}

// ---------------------------------------------------------------- Tailscale

pub fn tailscale_bin() -> Option<String> {
    let candidates = if cfg!(windows) {
        vec![r"C:\Program Files\Tailscale\tailscale.exe".to_string()]
    } else {
        vec!["/Applications/Tailscale.app/Contents/MacOS/Tailscale".to_string(), "/usr/local/bin/tailscale".into()]
    };
    candidates.into_iter().find(|p| Path::new(p).exists()).or_else(|| which("tailscale"))
}

/// Run the Tailscale CLI. On macOS the CLI is the Tailscale app binary itself; started from another
/// app (no terminal) it tries to open its GUI and prints nothing useful unless TAILSCALE_BE_CLI is set.
fn tailscale_cli(bin: &str, args: &[&str]) -> crate::util::Out {
    match crate::util::command(bin).args(args).env("TAILSCALE_BE_CLI", "1").output() {
        Ok(o) => crate::util::Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into(),
            stderr: String::from_utf8_lossy(&o.stderr).into(),
        },
        Err(e) => crate::util::Out { code: -1, stdout: String::new(), stderr: e.to_string() },
    }
}

pub fn tailscale_status() -> Value {
    let Some(bin) = tailscale_bin() else {
        return json!({"installed": false, "running": false, "peers": []});
    };
    let out = tailscale_cli(&bin, &["status", "--json"]);
    let v: Value = serde_json::from_str(&out.stdout).unwrap_or(Value::Null);
    let state = v["BackendState"].as_str().unwrap_or("");
    if v.is_null() {
        // Couldn't read Tailscale's answer at all: report that instead of "not connected".
        let why = format!("{} {}", out.stdout.trim(), out.stderr.trim());
        return json!({"installed": true, "running": false, "unreadable": true, "detail": why.trim(), "peers": []});
    }
    let peers: Vec<Value> = v["Peer"]
        .as_object()
        .map(|m| {
            m.values()
                .map(|p| {
                    json!({
                        "name": p["HostName"], "dns": p["DNSName"].as_str().unwrap_or("").trim_end_matches('.'),
                        "os": p["OS"], "online": p["Online"],
                        "ip": p["TailscaleIPs"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "installed": true,
        "running": state == "Running",
        "needs_login": state == "NeedsLogin",
        "self_name": v["Self"]["HostName"],
        "self_ip": v["Self"]["TailscaleIPs"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null),
        "peers": peers,
    })
}

/// What to do so Tailscale stays connected (PC Bridge can't reach the PC without it).
#[derive(Debug, PartialEq)]
pub enum TailscaleFix {
    Nothing,
    /// The Tailscale app/service isn't answering: open it.
    OpenApp,
    /// Tailscale is open but disconnected ("Stopped"): connect again.
    Connect,
}

/// A signed-out Tailscale (`NeedsLogin`) is left alone: only the user can sign in.
pub fn tailscale_fix(backend_state: Option<&str>, unreadable: bool) -> TailscaleFix {
    if unreadable {
        return TailscaleFix::OpenApp;
    }
    match backend_state {
        Some("Stopped") => TailscaleFix::Connect,
        _ => TailscaleFix::Nothing,
    }
}

/// Keep Tailscale running and connected. Called every minute by the background watcher.
pub fn keep_tailscale_up() -> TailscaleFix {
    let Some(bin) = tailscale_bin() else {
        return TailscaleFix::Nothing;
    };
    let out = tailscale_cli(&bin, &["status", "--json"]);
    let v: Value = serde_json::from_str(&out.stdout).unwrap_or(Value::Null);
    let fix = tailscale_fix(v["BackendState"].as_str(), v.is_null());
    match fix {
        TailscaleFix::OpenApp => {
            if cfg!(target_os = "macos") {
                let _ = run("open", &["-g", "-a", "Tailscale"]);
            } else if cfg!(windows) {
                let gui = r"C:\Program Files\Tailscale\tailscale-ipn.exe";
                if Path::new(gui).exists() {
                    let _ = crate::util::command(gui).spawn();
                }
            }
        }
        TailscaleFix::Connect => {
            let _ = tailscale_cli(&bin, &["up"]);
        }
        TailscaleFix::Nothing => {}
    }
    fix
}

/// Windows: keep Tailscale connected even when nobody is signed in to Windows (best effort).
pub fn tailscale_unattended() {
    if cfg!(windows) {
        if let Some(bin) = tailscale_bin() {
            let _ = tailscale_cli(&bin, &["set", "--unattended=true"]);
        }
    }
}

#[tauri::command]
pub async fn tailscale_check() -> Result<Value, String> {
    blocking(|| Ok(tailscale_status())).await
}

// ---------------------------------------------------------------- Pairing

fn computer_name() -> String {
    if cfg!(target_os = "macos") {
        let o = run("scutil", &["--get", "ComputerName"]);
        if o.ok() {
            return o.stdout.trim().to_string();
        }
    }
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Mac".into())
}

#[tauri::command]
pub async fn pair_pc(host: String, code: String) -> Result<Value, String> {
    blocking(move || {
        let host = host.trim().trim_end_matches('.').to_string();
        let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        if code.len() != 6 {
            return Err("The pairing code has 6 digits — please check it on the PC screen.".into());
        }
        let c = AgentClient::new(format!("http://{host}:8765"), None);
        c.health().map_err(|e| {
            format!(
                "Can't reach PC Bridge on '{host}'. Is the PC on, with PC Bridge open and Tailscale connected? ({e})"
            )
        })?;
        let device_id = ensure_device_id()?;
        let r = c.pair(&code, &computer_name(), &device_id).map_err(|e| e.to_string())?;
        let token = r["token"].as_str().ok_or("The PC didn't send a token")?;
        secrets::set_token(token)?;
        let mut cfg = BridgeConfig::load();
        cfg.pc_host = host;
        cfg.pc_root = r["root"].as_str().unwrap_or(r"D:\PCBridge").to_string();
        cfg.pc_hostname = r["hostname"].as_str().unwrap_or("").to_string();
        cfg.pc_mac_address = r["mac_address"].as_str().unwrap_or("").to_string();
        cfg.save().map_err(|e| e.to_string())?;
        Ok(json!({"hostname": cfg.pc_hostname, "root": cfg.pc_root}))
    })
    .await
}

/// This Mac's stable pairing id, created on first use.
fn ensure_device_id() -> Result<String, String> {
    let mut cfg = BridgeConfig::load();
    if cfg.device_id.is_empty() {
        cfg.device_id = crate::util::random_key(24);
        cfg.save().map_err(|e| e.to_string())?;
    }
    Ok(cfg.device_id)
}

/// Once per start: tag this Mac's entry on the PC with its id. This also removes older duplicate
/// pairings of this Mac that earlier versions left behind (they had no id).
pub fn claim_device_once() {
    let cfg = BridgeConfig::load();
    let (Some(c), Ok(device_id)) = (client(&cfg), ensure_device_id()) else { return };
    for _ in 0..10 {
        match c.post_json("/pair/claim", &json!({"device_id": device_id, "device_name": computer_name()})) {
            // PC off or asleep: try again in a minute (for up to 10 minutes).
            Err(bridge_core::client::ClientError::Unreachable(_)) => {
                std::thread::sleep(std::time::Duration::from_secs(60))
            }
            // Done, or an older PC helper without /pair/claim (it's tried again on the next start).
            _ => return,
        }
    }
}

// ---------------------------------------------------------------- More than one PC

/// Most extra PCs this Mac keeps (each one is asked about its queue before a job is sent).
const MAX_EXTRA_PCS: usize = 4;

fn extra_client(pc: &ExtraPc) -> AgentClient {
    AgentClient::new(pc.base_url(), secrets::get_extra_token(&pc.id))
}

/// Every PC this Mac may have sent a job to, also the ones switched off for new jobs.
pub fn all_clients(cfg: &BridgeConfig) -> Vec<AgentClient> {
    let main = cfg.is_paired().then(|| AgentClient::new(cfg.base_url(), secrets::get_token()));
    main.into_iter().chain(cfg.extra_pcs.iter().filter(|pc| !pc.host.is_empty()).map(extra_client)).collect()
}

/// The PC a job came from: the main PC for `None`/"main", else that extra PC.
fn client_for(cfg: &BridgeConfig, pc: Option<&str>) -> Result<AgentClient, String> {
    match pc.filter(|p| !p.is_empty() && *p != "main") {
        None => client(cfg).ok_or_else(|| "Not paired".to_string()),
        Some(id) => cfg
            .extra_pcs
            .iter()
            .find(|p| p.id == id)
            .map(extra_client)
            .ok_or_else(|| "That PC isn't paired any more.".to_string()),
    }
}

/// Pair one more PC with the code shown on it. Its key gets its own file; the main PC is untouched.
#[tauri::command]
pub async fn add_extra_pc(host: String, code: String) -> Result<Value, String> {
    blocking(move || {
        let host = host.trim().trim_end_matches('.').to_string();
        let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        if host.is_empty() {
            return Err("Type the PC's name or address.".into());
        }
        if code.len() != 6 {
            return Err("The pairing code has 6 digits — please check it on the PC screen.".into());
        }
        let cfg = BridgeConfig::load();
        if !cfg.is_paired() {
            return Err("Pair your main PC first.".into());
        }
        if host.eq_ignore_ascii_case(&cfg.pc_host) {
            return Err("That's already your main PC.".into());
        }
        let existing = cfg.extra_pcs.iter().find(|p| p.host.eq_ignore_ascii_case(&host)).map(|p| p.id.clone());
        if existing.is_none() && cfg.extra_pcs.len() >= MAX_EXTRA_PCS {
            return Err(format!("PC Bridge can use up to {} PCs. Remove one first.", MAX_EXTRA_PCS + 1));
        }
        let c = AgentClient::new(format!("http://{host}:8765"), None);
        c.health().map_err(|e| {
            format!(
                "Can't reach PC Bridge on '{host}'. Is the PC on, with PC Bridge open and Tailscale connected? ({e})"
            )
        })?;
        let id = existing.unwrap_or_else(|| crate::util::random_key(12));
        // Its own device id on that PC: pairing with the main PC's id would replace the main
        // pairing if this turned out to be the same PC under another address.
        let device_id = format!("{}.{id}", ensure_device_id()?);
        let r = c.pair(&code, &computer_name(), &device_id).map_err(|e| e.to_string())?;
        let token = r["token"].as_str().ok_or("The PC didn't send a token")?;
        let name = r["hostname"].as_str().unwrap_or("").to_string();
        if !name.is_empty() && name.eq_ignore_ascii_case(&cfg.pc_hostname) {
            // Same PC as the main one: take back the key it just gave out.
            let _ = AgentClient::new(format!("http://{host}:8765"), Some(token.to_string()))
                .post_json("/pair/forget", &json!({}));
            return Err("That's your main PC under another address.".into());
        }
        secrets::set_extra_token(&id, token)?;
        let pc = ExtraPc {
            id: id.clone(),
            name,
            host,
            mac_address: r["mac_address"].as_str().unwrap_or("").to_string(),
            root: r["root"].as_str().unwrap_or(r"D:\PCBridge").to_string(),
            ..Default::default()
        };
        let mut cfg = BridgeConfig::load();
        match cfg.extra_pcs.iter_mut().find(|p| p.id == id) {
            Some(old) => *old = pc.clone(),
            None => cfg.extra_pcs.push(pc.clone()),
        }
        cfg.save().map_err(|e| e.to_string())?;
        forget_extras_snapshot();
        Ok(json!({"id": pc.id, "name": pc.label()}))
    })
    .await
}

/// Switch an extra PC on or off for new jobs (it stays paired).
#[tauri::command]
pub fn set_extra_pc_enabled(id: String, enabled: bool) -> Result<(), String> {
    let mut cfg = BridgeConfig::load();
    let pc = cfg.extra_pcs.iter_mut().find(|p| p.id == id).ok_or("That PC isn't paired any more.")?;
    pc.enabled = enabled;
    cfg.save().map_err(|e| e.to_string())?;
    forget_extras_snapshot();
    Ok(())
}

/// Only after the user confirmed: unpair one extra PC. Removes its settings and its key, nothing else.
#[tauri::command]
pub async fn remove_extra_pc(id: String) -> Result<(), String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        let pc = cfg.extra_pcs.iter().find(|p| p.id == id).cloned().ok_or("That PC isn't paired any more.")?;
        // Tell that PC first so this Mac's key stops working there (ignored if it's off).
        let _ = extra_client(&pc).post_json("/pair/forget", &json!({}));
        secrets::clear_extra_token(&pc.id);
        let mut cfg = BridgeConfig::load();
        cfg.extra_pcs.retain(|p| p.id != id);
        cfg.save().map_err(|e| e.to_string())?;
        forget_extras_snapshot();
        Ok(())
    })
    .await
}

/// What the extra PCs last said: their chips and their job lists. Refreshed in the background at
/// most every [`EXTRAS_EVERY`], only while a page asks, never on the Status page's own checks.
struct ExtrasSnapshot {
    at: std::time::Instant,
    pcs: Vec<Value>,
    jobs: Vec<Value>,
}
static EXTRAS: Mutex<Option<ExtrasSnapshot>> = Mutex::new(None);
static EXTRAS_BUSY: AtomicBool = AtomicBool::new(false);
const EXTRAS_EVERY: Duration = Duration::from_secs(8);
/// Jobs kept per extra PC (newest first as the PC sends them).
const EXTRA_JOBS_MAX: usize = 100;

fn forget_extras_snapshot() {
    *EXTRAS.lock().unwrap() = None;
}

/// One PC's chip: online, GPU load and queue. `gpu_pct` is null when unknown.
fn pc_chip(id: &str, name: &str, main: bool, enabled: bool, c: &AgentClient) -> Value {
    let st = if enabled || main { c.status().ok() } else { None };
    let gpu_pct = st
        .as_ref()
        .and_then(|_| c.get_json("/gpu", 4).ok())
        .and_then(|g| g["gpus"].as_array()?.iter().filter_map(|x| x["utilization"].as_f64()).reduce(f64::max));
    json!({
        "id": id, "name": name, "main": main, "enabled": enabled, "online": st.is_some(),
        "gpu_pct": gpu_pct,
        "queue_depth": st.as_ref().and_then(|s| s["queue_depth"].as_u64()),
        "running": st.as_ref().and_then(|s| s["running"].as_array().map(|a| a.len())),
    })
}

fn refresh_extras_if_old() {
    let fresh = EXTRAS.lock().unwrap().as_ref().is_some_and(|s| s.at.elapsed() < EXTRAS_EVERY);
    if fresh || EXTRAS_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let cfg = BridgeConfig::load();
        let main = client(&cfg);
        let folders = &cfg.shared_folders;
        let (pcs, jobs) = std::thread::scope(|s| {
            let main_chip = main.as_ref().map(|c| {
                let label = cfg.main_pc_label().to_string();
                s.spawn(move || pc_chip("main", &label, true, true, c))
            });
            let extras: Vec<_> = cfg
                .extra_pcs
                .iter()
                .map(|pc| {
                    s.spawn(move || {
                        let c = extra_client(pc);
                        let chip = pc_chip(&pc.id, pc.label(), false, pc.enabled, &c);
                        let mapper = PathMapper::new(folders.clone(), pc.root.clone());
                        let jobs: Vec<Value> = if chip["online"] == true {
                            c.jobs().ok().and_then(|j| j.as_array().cloned()).unwrap_or_default()
                        } else {
                            vec![]
                        };
                        let jobs: Vec<Value> = jobs
                            .into_iter()
                            .take(EXTRA_JOBS_MAX)
                            .map(|mut j| {
                                j["mac_outputs"] = json!(mac_outputs(&mapper, &j));
                                j["pc_id"] = json!(pc.id);
                                j["pc_name"] = json!(pc.label());
                                j
                            })
                            .collect();
                        (chip, jobs)
                    })
                })
                .collect();
            let mut pcs: Vec<Value> = main_chip.and_then(|h| h.join().ok()).into_iter().collect();
            let mut jobs = vec![];
            for h in extras {
                if let Ok((chip, j)) = h.join() {
                    pcs.push(chip);
                    jobs.extend(j);
                }
            }
            (pcs, jobs)
        });
        *EXTRAS.lock().unwrap() = Some(ExtrasSnapshot { at: std::time::Instant::now(), pcs, jobs });
        EXTRAS_BUSY.store(false, Ordering::SeqCst);
    });
}

/// Chips for every paired PC (main first), from the last background look. Empty with one PC.
#[tauri::command]
pub fn pcs_overview() -> Value {
    let cfg = BridgeConfig::load();
    if cfg.extra_pcs.is_empty() {
        return json!([]);
    }
    refresh_extras_if_old();
    json!(EXTRAS.lock().unwrap().as_ref().map(|s| s.pcs.clone()).unwrap_or_default())
}

fn mac_outputs(mapper: &PathMapper, j: &Value) -> Vec<String> {
    j["outputs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|o| o.as_str())
                .filter_map(|o| mapper.rel_to_mac(o))
                .map(|p| p.display().to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub fn unpair() -> Result<(), String> {
    // Tell the PC first so this Mac's key stops working there (ignored if the PC is off).
    if let Some(c) = client(&BridgeConfig::load()) {
        let _ = c.post_json("/pair/forget", &json!({}));
    }
    secrets::clear_token();
    let mut cfg = BridgeConfig::load();
    cfg.pc_host.clear();
    cfg.save().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Syncthing (shared folders)

/// Held while starting or restarting this Mac's Syncthing, so the keep-alive loop and a Restart
/// click never start a second copy.
static SYNC_START: Mutex<()> = Mutex::new(());

pub fn ensure_local_syncthing(state: &AppState, cfg: &mut BridgeConfig) -> Result<syncthing::Syncthing, String> {
    let _one_at_a_time = SYNC_START.lock().unwrap_or_else(|e| e.into_inner());
    start_local_syncthing(state, cfg)
}

fn start_local_syncthing(state: &AppState, cfg: &mut BridgeConfig) -> Result<syncthing::Syncthing, String> {
    if cfg.syncthing_api_key.is_empty() {
        cfg.syncthing_api_key = crate::util::random_key(32);
        cfg.save().map_err(|e| e.to_string())?;
    }
    let st = syncthing::Syncthing::new(cfg.syncthing_api_key.clone());
    if st.alive() {
        return Ok(st);
    }
    let bin = if cfg!(target_os = "macos") {
        syncthing::download_macos()?
    } else {
        which("syncthing").map(PathBuf::from).ok_or("Syncthing isn't installed")?
    };
    let child = syncthing::start(&bin, &syncthing::home().join("data"), &cfg.syncthing_api_key)?;
    state.procs.lock().unwrap().syncthing = Some(child);
    for _ in 0..40 {
        if st.alive() {
            return Ok(st);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("Syncthing didn't start".into())
}

#[tauri::command]
pub async fn share_folders(folders: Vec<String>, state: State<'_, AppState>) -> Result<Value, String> {
    let state = state.inner().clone();
    blocking(move || {
        let mut cfg = BridgeConfig::load();
        let mut mapper = PathMapper::new(vec![], cfg.pc_root.clone());
        let mut list: Vec<SharedFolder> = vec![];
        for f in folders {
            let p = PathBuf::from(&f);
            if !p.is_dir() {
                return Err(format!("{f} isn't a folder"));
            }
            if let Some(existing) = cfg.shared_folders.iter().find(|s| s.mac_path == f) {
                list.push(existing.clone());
            } else {
                list.push(SharedFolder { mac_path: f.clone(), name: mapper.suggest_name(&p) });
            }
            mapper.folders = list.clone();
        }
        cfg.shared_folders = list.clone();
        cfg.save().map_err(|e| e.to_string())?;
        apply_sharing(&state, &mut cfg)
    })
    .await
}

/// Set up (or refresh) the shared folders on both computers' Syncthing. Safe to repeat: it is also
/// run at start so folders shared by an older version pick up new settings (ignores, versioning).
pub fn apply_sharing(state: &AppState, cfg: &mut BridgeConfig) -> Result<Value, String> {
    let list = cfg.shared_folders.clone();
    {
        let st = ensure_local_syncthing(state, cfg)?;
        let mac_id = st.device_id()?;
        let c = client(cfg).ok_or("Pair with the PC first")?;
        let names: Vec<String> = list.iter().map(|f| f.name.clone()).collect();
        let r = c
            .post_json(
                "/syncthing/share",
                &json!({"mac_device_id": mac_id, "mac_name": computer_name(), "folders": names}),
            )
            .map_err(|e| e.to_string())?;
        let pc_id = r["pc_device_id"].as_str().ok_or("The PC didn't return its Syncthing ID")?.to_string();
        // Its Tailscale address too: the name alone stops working when this Mac can't look it up.
        let mut addresses = vec![format!("tcp://{}:22000", cfg.pc_host)];
        addresses.extend(bridge_core::tailnet::tailscale_ip(&cfg.pc_host).map(|ip| format!("tcp://{ip}:22000")));
        st.add_device(&pc_id, "PC", &addresses)?;
        for f in &list {
            st.share_folder(&f.name, Path::new(&f.mac_path), std::slice::from_ref(&pc_id))?;
        }
        Ok(json!({"folders": list, "mac_device_id": mac_id, "pc_device_id": pc_id}))
    }
}

// ---------------------------------------------------------------- Copy service health

/// Last health check of both computers' Syncthing (the copy service), made in the background.
#[derive(Default)]
struct SyncHealth {
    mac: syncthing::HealthTracker,
    /// None when the PC wasn't asked or couldn't be: unpaired, unreachable, or an older helper.
    pc: Option<syncthing::HealthTracker>,
}
static SYNC_HEALTH: Mutex<Option<SyncHealth>> = Mutex::new(None);

fn sync_health_json() -> Value {
    let g = SYNC_HEALTH.lock().unwrap();
    match g.as_ref() {
        Some(h) => json!({"mac": h.mac.to_json(), "pc": h.pc.as_ref().map(|t| t.to_json())}),
        None => json!({"mac": null, "pc": null}),
    }
}

/// The PC helper's check of its own Syncthing. None: nothing to learn (helper older than this
/// feature, PC unreachable, Syncthing not set up there).
fn pc_sync_probe(cfg: &BridgeConfig) -> Option<syncthing::Probe> {
    let c = client(cfg)?;
    let timeout = syncthing::PROBE_TIMEOUT.as_secs() + 10;
    c.get_json("/sync/health", timeout).ok().as_ref().and_then(syncthing::Probe::from_pc)
}

/// Runs for the life of the Mac app: once a minute, times a cheap call to this Mac's Syncthing and
/// asks the PC helper to do the same for the PC's. Never part of the Status page's frequent checks.
pub fn sync_health_loop() {
    std::thread::sleep(Duration::from_secs(30));
    loop {
        let cfg = BridgeConfig::load();
        let set_up = !cfg.shared_folders.is_empty() && !cfg.syncthing_api_key.is_empty();
        let mac = set_up.then(|| {
            syncthing::Syncthing::with_timeout(cfg.syncthing_api_key.clone(), syncthing::PROBE_TIMEOUT).ping()
        });
        let pc = if set_up { pc_sync_probe(&cfg) } else { None };
        let mut g = SYNC_HEALTH.lock().unwrap();
        let h = g.get_or_insert_with(Default::default);
        match mac {
            Some(p) => {
                h.mac.observe(p);
            }
            None => h.mac = Default::default(),
        }
        match pc {
            Some(p) => {
                h.pc.get_or_insert_with(Default::default).observe(p);
            }
            None => h.pc = None,
        }
        drop(g);
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Is a Syncthing process listening on its address (maybe one this app run didn't start)?
fn sync_port_open() -> bool {
    syncthing::API_ADDR
        .parse()
        .map(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_millis(500)).is_ok())
        .unwrap_or(false)
}

/// Stop this Mac's Syncthing: ask it to quit, give it 10 s, then stop it. Also stops a copy left
/// running by an earlier run of the app that still holds PC Bridge's private address.
fn stop_local_syncthing(state: &AppState, cfg: &BridgeConfig) {
    let _ = syncthing::Syncthing::with_timeout(cfg.syncthing_api_key.clone(), Duration::from_secs(5)).shutdown();
    let wait_until_gone = |gone: &mut dyn FnMut() -> bool| {
        for _ in 0..20 {
            if gone() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        false
    };
    if let Some(mut child) = state.procs.lock().unwrap().syncthing.take() {
        if !wait_until_gone(&mut || matches!(child.try_wait(), Ok(Some(_)))) {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
    if wait_until_gone(&mut || !sync_port_open()) {
        return;
    }
    let port = syncthing::API_ADDR.rsplit(':').next().unwrap_or("8385");
    let pids = run("/usr/sbin/lsof", &["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"]).stdout;
    for pid in pids.lines().map(str::trim).filter(|p| p.parse::<u32>().is_ok()) {
        // Only ever a Syncthing: never stop another program that happens to use the port.
        if run("/bin/ps", &["-p", pid, "-o", "comm="]).stdout.to_lowercase().contains("syncthing") {
            let _ = run("/bin/kill", &[pid]);
        }
    }
    wait_until_gone(&mut || !sync_port_open());
}

/// "Restart it" on the copy service notice: stop this Mac's Syncthing cleanly, then start it again
/// the usual way. Only ever on a click.
#[tauri::command]
pub async fn restart_mac_sync(state: State<'_, AppState>) -> Result<(), String> {
    let state = state.inner().clone();
    blocking(move || {
        let mut cfg = BridgeConfig::load();
        if cfg.syncthing_api_key.is_empty() {
            return Err("Folder copying isn't set up on this Mac yet.".into());
        }
        {
            let _one_at_a_time = SYNC_START.lock().unwrap_or_else(|e| e.into_inner());
            stop_local_syncthing(&state, &cfg);
            start_local_syncthing(&state, &mut cfg)?;
        }
        // Check it at once (outside the lock: Status reads it), so the notice goes away now.
        let probe = syncthing::Syncthing::with_timeout(cfg.syncthing_api_key.clone(), syncthing::PROBE_TIMEOUT).ping();
        if let Some(h) = SYNC_HEALTH.lock().unwrap().as_mut() {
            h.mac = Default::default();
            h.mac.observe(probe);
        }
        Ok(())
    })
    .await
}

/// "Restart it on the PC": the PC helper restarts the PC's Syncthing.
#[tauri::command]
pub async fn restart_pc_sync() -> Result<String, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        let c = client(&cfg).ok_or("Pair with the PC first")?;
        let r = c.post_json("/sync/restart", &json!({})).map_err(|e| match e {
            bridge_core::client::ClientError::Refused(_) => {
                "The PC's helper is too old to do this. It updates itself; meanwhile, restart PC Bridge on the PC."
                    .to_string()
            }
            e => e.to_string(),
        })?;
        // Check again from scratch on the next round instead of showing the old state.
        if let Some(h) = SYNC_HEALTH.lock().unwrap().as_mut() {
            h.pc = None;
        }
        Ok(r["message"].as_str().unwrap_or("Restarting the copy service on the PC.").to_string())
    })
    .await
}

/// Time the PC saved over the last 7 days, counted only where the Mac's time is known from real
/// Mac runs of the same kind of job (see bridge_core::router::time_saved).
#[tauri::command]
pub async fn time_saved() -> Result<Value, String> {
    blocking(|| {
        const WEEK: u64 = 7 * 24 * 3600;
        let h = bridge_core::router::History::open(&home_dir().join("history.sqlite")).map_err(|e| e.to_string())?;
        Ok(json!(h.time_saved(unix_now().saturating_sub(WEEK) as i64)))
    })
    .await
}

// ---------------------------------------------------------------- Claude connection

#[tauri::command]
pub fn claude_preview() -> Value {
    let home = user_home();
    let bin_dir = home_dir().join("bin");
    let desktop = cc::claude_desktop_config(&home);
    json!({
        "claude_md_snippet": cc::CLAUDE_MD_SNIPPET,
        "changes": [
            {"what": "Claude Code: add the PC Bridge connection", "path": cc::claude_code_config(&home), "exists": cc::claude_code_config(&home).exists()},
            {"what": "Claude Desktop: add the PC Bridge connection", "path": desktop, "exists": desktop.exists()},
            {"what": "Your Claude instructions (CLAUDE.md): add the routing rules shown below", "path": cc::claude_md(&home), "exists": cc::claude_md(&home).exists()},
            {"what": "Install helper commands (ffmpeg, python, blender, docker, npm…) that forward heavy jobs", "path": bin_dir, "exists": bin_dir.exists()},
            {"what": "Add those helpers to your Terminal's search path", "path": home.join(".zshrc"), "exists": home.join(".zshrc").exists()},
        ],
        "installed": {
            "claude_code": cc::mcp_installed(&cc::claude_code_config(&home)),
            "claude_desktop": cc::mcp_installed(&desktop),
        }
    })
}

#[tauri::command]
pub fn claude_install(include_claude_md: bool, include_shims: bool) -> Result<Vec<String>, String> {
    let home = user_home();
    let bin = exe_path();
    let mut done = vec![];
    cc::install_mcp(&cc::claude_code_config(&home), &bin)?;
    done.push("Connected Claude Code".to_string());
    cc::install_mcp(&cc::claude_desktop_config(&home), &bin)?;
    done.push("Connected Claude Desktop (restart it to see PC Bridge)".into());
    if include_claude_md {
        cc::install_claude_md(&cc::claude_md(&home))?;
        done.push("Added routing rules to CLAUDE.md".into());
    }
    if include_shims {
        let bin_dir = home_dir().join("bin");
        cc::install_shims(&bin_dir, &bin, detect::SHIM_TOOLS)?;
        cc::install_path(&home, &bin_dir)?;
        done.push(format!("Installed {} helper commands", detect::SHIM_TOOLS.len()));
    }
    *CLAUDE_SETUP_AT.lock().unwrap() = Some(SystemTime::now());
    Ok(done)
}

// ---------------------------------------------------------------- after an update

/// First start of a new version: refresh the parts of Claude's setup that are installed (new
/// routing rules, helper commands) and remember to show "What's new". Release builds running from
/// Applications only, so a development build never points Claude at itself.
pub fn after_update() {
    let version = env!("CARGO_PKG_VERSION");
    let mut cfg = BridgeConfig::load();
    if cfg.seen_version == version {
        return;
    }
    if !cfg.setup_complete {
        cfg.seen_version = version.into(); // a fresh install: nothing new to tell
        let _ = cfg.save();
        return;
    }
    let exe = exe_path();
    let refreshed = if cfg!(debug_assertions) || !exe.starts_with("/Applications/") {
        vec![]
    } else {
        cc::refresh_installed(&user_home(), &home_dir().join("bin"), &exe, detect::SHIM_TOOLS).unwrap_or_default()
    };
    *CLAUDE_SETUP_AT.lock().unwrap() = Some(SystemTime::now());
    set_news(&cfg.seen_version, refreshed);
}

/// Keep this version's news for the window.
pub fn set_news(previous: &str, refreshed: Vec<String>) {
    *WHATS_NEW.lock().unwrap() = Some(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "previous": previous,
        "refreshed": refreshed,
        "items": crate::news::this_version(),
    }));
}

pub fn has_news() -> bool {
    WHATS_NEW.lock().unwrap().is_some()
}

#[tauri::command]
pub fn whats_new() -> Value {
    WHATS_NEW.lock().unwrap().clone().unwrap_or(Value::Null)
}

#[tauri::command]
pub fn dismiss_whats_new() -> Result<(), String> {
    if cfg!(windows) {
        *WHATS_NEW.lock().unwrap() = None;
        return crate::win::news_read();
    }
    let mut cfg = BridgeConfig::load();
    cfg.seen_version = env!("CARGO_PKG_VERSION").into();
    *WHATS_NEW.lock().unwrap() = None;
    cfg.save().map_err(|e| e.to_string())
}

/// `ps` elapsed time (`[[dd-]hh:]mm:ss`) in seconds.
pub fn parse_etime(s: &str) -> Option<u64> {
    let (days, rest) = match s.trim().split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s.trim()),
    };
    let parts: Vec<u64> = rest.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some(days * 86400 + secs)
}

/// From `ps -axo etime=,comm=` output: Claude Code sessions and whether Claude Desktop is open,
/// counting only those running longer than `older_than` seconds.
pub fn count_claude_sessions(ps: &str, older_than: u64) -> (usize, bool) {
    let mut code = 0;
    let mut desktop = false;
    for line in ps.lines() {
        let line = line.trim_start();
        let Some((etime, comm)) = line.split_once(char::is_whitespace) else { continue };
        let Some(age) = parse_etime(etime) else { continue };
        if age <= older_than {
            continue;
        }
        let comm = comm.trim();
        if comm.ends_with("/claude") || comm == "claude" {
            code += 1;
        } else if comm.ends_with("/Claude.app/Contents/MacOS/Claude") {
            desktop = true;
        }
    }
    (code, desktop)
}

/// Claude sessions opened before Claude's setup changed in this app run: they don't see the new
/// PC Bridge tools or rules until a new session starts.
#[tauri::command]
pub fn stale_claude_sessions() -> Value {
    let Some(at) = *CLAUDE_SETUP_AT.lock().unwrap() else {
        return json!({"code": 0, "desktop": false});
    };
    let since = SystemTime::now().duration_since(at).map(|d| d.as_secs()).unwrap_or(0);
    let out = run("/bin/ps", &["-axo", "etime=,comm="]);
    let (code, desktop) = count_claude_sessions(&out.stdout, since);
    json!({"code": code, "desktop": desktop})
}

#[tauri::command]
pub fn claude_uninstall() -> Result<(), String> {
    let home = user_home();
    let _ = cc::uninstall_mcp(&cc::claude_code_config(&home));
    let _ = cc::uninstall_mcp(&cc::claude_desktop_config(&home));
    let _ = cc::uninstall_claude_md(&cc::claude_md(&home));
    cc::uninstall_path(&home);
    let _ = std::fs::remove_dir_all(home_dir().join("bin"));
    Ok(())
}

// ---------------------------------------------------------------- Network check

fn default_interface_kind() -> (String, String) {
    if !cfg!(target_os = "macos") {
        return ("unknown".into(), String::new());
    }
    let route = run("route", &["-n", "get", "default"]).stdout;
    let iface = route
        .lines()
        .find_map(|l| l.trim().strip_prefix("interface:"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let ports = run("networksetup", &["-listallhardwareports"]).stdout;
    let mut last_port = String::new();
    for line in ports.lines() {
        if let Some(p) = line.strip_prefix("Hardware Port: ") {
            last_port = p.to_string();
        }
        if line.strip_prefix("Device: ").map(|d| d.trim() == iface).unwrap_or(false) {
            let kind = if last_port.contains("Wi-Fi") { "wifi" } else { "ethernet" };
            return (kind.into(), last_port);
        }
    }
    ("unknown".into(), iface)
}

pub fn network_advice(kind: &str, mbps: f64) -> String {
    let speed = if mbps >= 500.0 {
        "fast — great for big video files"
    } else if mbps >= 150.0 {
        "good — fine for most jobs"
    } else if mbps >= 50.0 {
        "OK — small and medium files are fine; huge files will take a while to copy"
    } else {
        "slow — big files will take a long time to copy, so PC Bridge will keep more jobs on the Mac"
    };
    let mut s = format!("Your Mac ↔ PC speed is about {mbps:.0} Mbit/s: {speed}.");
    if kind == "wifi" {
        s.push_str(" Your Mac is on Wi-Fi. If you often send large videos, a USB-C Ethernet adapter (about $20–30) plugged into your router can make transfers several times faster.");
    } else if kind == "ethernet" {
        s.push_str(" Your Mac is on a wired connection — the best you can do.");
    }
    s
}

#[tauri::command]
pub async fn network_check() -> Result<Value, String> {
    blocking(|| {
        let mut cfg = BridgeConfig::load();
        let c = client(&cfg).ok_or("Pair with the PC first")?;
        let (kind, port) = default_interface_kind();
        let (up, down) = c.speedtest(20).map_err(|e| e.to_string())?;
        let mbps = up.min(down);
        cfg.measured_mbps = mbps;
        cfg.save().map_err(|e| e.to_string())?;
        Ok(json!({"kind": kind, "port": port, "up_mbps": up, "down_mbps": down, "advice": network_advice(&kind, mbps)}))
    })
    .await
}

// ---------------------------------------------------------------- Final test

#[tauri::command]
pub async fn final_test() -> Result<Value, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        let share = cfg.shared_folders.first().cloned().ok_or("Share at least one folder first")?;
        let cwd = PathBuf::from(&share.mac_path);
        let engine = Engine::from_config(cfg.clone());
        let args: Vec<String> = [
            "-y", "-hide_banner", "-f", "lavfi", "-i", "testsrc2=duration=20:size=1920x1080:rate=30",
            "-c:v", "h264_nvenc", "-preset", "p5", "pcbridge-test-encode.mp4",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut io = Capture::default();
        let r = engine.run("ffmpeg", &args, &cwd, Some(Target::Pc), &mut io);
        if r.exit_code != 0 {
            return Err(format!(
                "The test encode didn't work (code {}). {}\n{}",
                r.exit_code,
                r.reason,
                io.stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")
            ));
        }
        // Rough Mac estimate: the M1 Pro's CPU encoder is ~4x slower than NVENC for 1080p H.264.
        let mac_est = r.seconds * bridge_core::router::default_speedup("ffmpeg", detect::JobKind::Gpu);
        let mut gpu_io = Capture::default();
        let code = "import torch;print('CUDA', torch.cuda.is_available(), torch.cuda.get_device_name(0) if torch.cuda.is_available() else '')";
        let py = engine.run("python", &["-c".into(), code.into()], &cwd, Some(Target::Pc), &mut gpu_io);
        Ok(json!({
            "encode_secs": r.seconds,
            "mac_est_secs": mac_est,
            "output": r.outputs.first().map(|p| p.display().to_string()).unwrap_or_else(|| cwd.join("pcbridge-test-encode.mp4").display().to_string()),
            "gpu_python": {"ok": py.exit_code == 0, "text": if py.exit_code == 0 { gpu_io.stdout.trim().to_string() } else {
                "Python GPU libraries (PyTorch) aren't installed on the PC yet. That's optional — video jobs already work.".to_string() }},
        }))
    })
    .await
}

// ---------------------------------------------------------------- Status & jobs

#[tauri::command]
pub async fn status_snapshot() -> Result<Value, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        let mac = memory::local_memory();
        let c = client(&cfg);
        // Status, GPU and copy progress at once, so one slow answer doesn't hold up the page.
        let (pc, gpu, sync, latency, link) = std::thread::scope(|s| {
            let pc = s.spawn(|| c.as_ref().map(|c| c.status()));
            let gpu = s.spawn(|| c.as_ref().and_then(|c| c.gpu().ok()));
            let sync = s.spawn(|| sync_progress(&cfg));
            // Round trip of the smallest request the PC answers: the "4 ms" in the header.
            let latency = s.spawn(|| {
                let c = c.as_ref()?;
                let t = std::time::Instant::now();
                c.health().ok()?;
                Some(t.elapsed().as_secs_f64() * 1000.0)
            });
            let kind = s.spawn(link_kind);
            (
                pc.join().ok().flatten(),
                gpu.join().ok().flatten(),
                sync.join().unwrap_or(json!([])),
                latency.join().ok().flatten(),
                kind.join().unwrap_or_else(|_| "unknown".into()),
            )
        });
        if let (Some(c), Some(Ok(_))) = (c.clone(), pc.as_ref()) {
            let mac = mac.clone();
            std::thread::spawn(move || {
                let _ = c.post_json("/peer/memory", &json!(mac));
            });
        }
        let (reachable, pc_status, err, kind) = match pc {
            Some(Ok(s)) => (true, s, Value::Null, "ok"),
            Some(Err(bridge_core::client::ClientError::Unauthorized)) => {
                (false, Value::Null, json!(bridge_core::shim::KEY_REFUSED), "unauthorized")
            }
            Some(Err(e)) => (false, Value::Null, json!(e.to_string()), "unreachable"),
            None => (false, Value::Null, json!("not paired"), "not_paired"),
        };
        let gpu = if reachable { gpu.unwrap_or(Value::Null) } else { Value::Null };
        Ok(json!({
            "paired": cfg.is_paired(),
            "reachable": reachable,
            "error": err,
            "error_kind": kind,
            "redirect_enabled": cfg.redirect_enabled,
            "route": route_mode(&cfg),
            "latency_ms": if reachable { json!(latency) } else { Value::Null },
            "link_kind": link,
            "measured_mbps": cfg.measured_mbps,
            "mac_name": computer_name(),
            "mac_chip": mac_chip(),
            "pc_hostname": cfg.pc_hostname,
            // How many extra PCs are paired (a count from the settings file, no network).
            "extra_pcs": cfg.extra_pcs.len(),
            "mac_memory": mac,
            "pc": pc_status,
            "gpu": gpu,
            "shared_folders": cfg.shared_folders,
            "sync": sync,
            // From the background check (once a minute), never measured here.
            "sync_health": sync_health_json(),
            // From the menu bar's own polling, never measured here.
            "gpu_warnings": gpu_warnings_now(&cfg),
        }))
    })
    .await
}

/// How far each shared folder's copy to the PC is (null when this Mac's Syncthing isn't running),
/// and whether it has stopped moving. Only reads what the background watch already found.
fn sync_progress(cfg: &BridgeConfig) -> Value {
    if cfg.syncthing_api_key.is_empty() {
        return json!([]);
    }
    let st = syncthing::Syncthing::new(cfg.syncthing_api_key.clone());
    let now = unix_now();
    let progress: Vec<_> = cfg.shared_folders.iter().map(|f| (f, st.pc_progress(&f.name))).collect();
    let mut track = COPY_TRACK.lock().unwrap();
    let track = track.get_or_insert_with(Default::default);
    track.retain(&cfg.shared_folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>());
    let names = BAD_NAMES.lock().unwrap().as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
    let details = STUCK_DETAIL.lock().unwrap();
    json!(progress
        .into_iter()
        .map(|(f, p)| match p {
            Some((pct, bytes, files)) => {
                let since = track.observe(&f.name, bytes, files, now);
                let detail = since.and_then(|_| details.as_ref()?.get(&f.name).cloned());
                json!({
                    "name": f.name, "percent": pct, "need_bytes": bytes, "need_files": files,
                    "stuck": since.is_some(), "stuck_since": since,
                    "bad_names": names.iter().filter(|n| n.folder == f.name).count(),
                    "pc_connected": detail.as_ref().and_then(|d| d.1),
                    "waiting_on": detail.map(|d| d.2).unwrap_or_default(),
                })
            }
            None => json!({"name": f.name, "percent": null}),
        })
        .collect::<Vec<_>>())
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------------------------------------------------------- Folder copy watch

/// Last look for names Windows refuses in the shared folders: (when, what was found).
static BAD_NAMES: Mutex<Option<(SystemTime, Vec<winnames::BadName>)>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);
/// Walking big folders reads every name (hundreds of thousands of files), so once an hour at most.
const NAME_SCAN_EVERY: Duration = Duration::from_secs(60 * 60);
static COPY_TRACK: Mutex<Option<copywatch::Tracker>> = Mutex::new(None);
/// For stuck folders, looked up in the background: folder → (when, PC connected?, a few files waiting).
type StuckDetail = (SystemTime, Option<bool>, Vec<String>);
static STUCK_DETAIL: Mutex<Option<HashMap<String, StuckDetail>>> = Mutex::new(None);

/// Look for refused names again in the background if the last look is old (never waits for it).
fn refresh_bad_names() {
    let fresh =
        BAD_NAMES.lock().unwrap().as_ref().is_some_and(|(at, _)| at.elapsed().unwrap_or_default() < NAME_SCAN_EVERY);
    if fresh || SCANNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let cfg = BridgeConfig::load();
        let roots: Vec<_> = cfg.shared_folders.iter().map(|f| (f.name.clone(), PathBuf::from(&f.mac_path))).collect();
        let found = winnames::scan(&roots, winnames::MAX_HITS);
        *BAD_NAMES.lock().unwrap() = Some((SystemTime::now(), found));
        SCANNING.store(false, Ordering::SeqCst);
    });
}

/// Names in the shared folders that Windows refuses, so they never reach the PC (last look).
#[tauri::command]
pub fn bad_names() -> Vec<winnames::BadName> {
    refresh_bad_names();
    let shared: Vec<String> = BridgeConfig::load().shared_folders.into_iter().map(|f| f.name).collect();
    let list = BAD_NAMES.lock().unwrap().as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
    list.into_iter().filter(|n| shared.contains(&n.folder)).collect()
}

/// Rename one refused name to its suggested name. Only when the user clicks Rename.
#[tauri::command]
pub async fn rename_bad_name(folder: String, path: String) -> Result<String, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        let f = cfg.shared_folders.iter().find(|f| f.name == folder).ok_or("That folder isn't shared any more.")?;
        let new_path = winnames::rename_to_suggested(Path::new(&f.mac_path), &path)?;
        // Drop it (and anything listed inside it) from the last look, so the notice updates now.
        if let Some((_, list)) = BAD_NAMES.lock().unwrap().as_mut() {
            let inside = format!("{path}/");
            list.retain(|n| n.folder != folder || (n.path != path && !n.path.starts_with(&inside)));
        }
        Ok(new_path)
    })
    .await
}

/// Runs for the life of the Mac app: keeps the refused-names list fresh, keeps watching copy
/// progress while the window is closed, and looks up why a stuck folder is stuck. All of the slow
/// work happens here, never in the Status page's frequent checks.
pub fn copy_watch_loop() {
    std::thread::sleep(Duration::from_secs(20));
    loop {
        let cfg = BridgeConfig::load();
        if !cfg.shared_folders.is_empty() {
            refresh_bad_names();
        }
        if !cfg.shared_folders.is_empty() && !cfg.syncthing_api_key.is_empty() {
            let _ = sync_progress(&cfg);
            let now = unix_now();
            let stuck: Vec<String> = {
                let t = COPY_TRACK.lock().unwrap();
                cfg.shared_folders
                    .iter()
                    .filter(|f| t.as_ref().is_some_and(|t| t.stuck_since(&f.name, now).is_some()))
                    .map(|f| f.name.clone())
                    .collect()
            };
            // Short timeouts: these answers are a hint, and can be slow on big folders.
            let st = syncthing::Syncthing::with_timeout(cfg.syncthing_api_key.clone(), Duration::from_secs(5));
            for name in &stuck {
                let old = STUCK_DETAIL.lock().unwrap().as_ref().and_then(|d| d.get(name).map(|x| x.0));
                if old.is_some_and(|at| at.elapsed().unwrap_or_default() < Duration::from_secs(5 * 60)) {
                    continue;
                }
                let detail = (SystemTime::now(), st.pc_connected(name), st.pc_waiting_on(name, 3).unwrap_or_default());
                STUCK_DETAIL.lock().unwrap().get_or_insert_with(HashMap::new).insert(name.clone(), detail);
            }
            if let Some(d) = STUCK_DETAIL.lock().unwrap().as_mut() {
                d.retain(|k, _| stuck.contains(k));
            }
        }
        std::thread::sleep(Duration::from_secs(60));
    }
}

#[tauri::command]
pub async fn jobs_list() -> Result<Value, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        let mapper = PathMapper::new(cfg.shared_folders.clone(), cfg.pc_root.clone());
        let pc_jobs = client(&cfg).and_then(|c| c.jobs().ok()).unwrap_or(json!([]));
        let several = !cfg.extra_pcs.is_empty();
        let mut jobs: Vec<Value> = pc_jobs
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut j| {
                j["mac_outputs"] = json!(mac_outputs(&mapper, &j));
                if several {
                    j["pc_name"] = json!(cfg.main_pc_label());
                }
                j
            })
            .collect();
        // Other PCs' jobs come from the background look, so this frequent check asks only the main PC.
        if several {
            refresh_extras_if_old();
            if let Some(s) = EXTRAS.lock().unwrap().as_ref() {
                jobs.extend(s.jobs.iter().cloned());
            }
        }
        let history = bridge_core::router::History::open(&home_dir().join("history.sqlite"))
            .map(|h| h.recent(100))
            .unwrap_or_default();
        Ok(json!({"pc_jobs": jobs, "history": history}))
    })
    .await
}

#[tauri::command]
pub async fn cancel_job(id: String, pc: Option<String>) -> Result<(), String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        client_for(&cfg, pc.as_deref())?.cancel(&id).map_err(|e| e.to_string())
    })
    .await
}

/// Run a job that hasn't started later ("tonight" = 01:00 on the PC's clock, "away" = once the PC
/// has been left alone for a while), or run it as normal again ("now"). Returns the job's summary.
#[tauri::command]
pub async fn schedule_job(id: String, when: String, pc: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let body = match when.as_str() {
            "tonight" => json!({"at_local": "01:00"}),
            "away" => json!({"when_idle_mins": bridge_core::mcp::WHEN_IDLE_MINS}),
            "now" => json!({"clear": true}),
            _ => return Err("Unknown choice".into()),
        };
        let cfg = BridgeConfig::load();
        client_for(&cfg, pc.as_deref())?.schedule(&id, &body).map_err(|e| e.to_string())
    })
    .await
}

/// Only on a click (after the user confirmed): delete PC Bridge's own files on the PC older than
/// `days` days. Never the shared folders. Returns what the PC freed.
#[tauri::command]
pub async fn pc_cleanup(days: u32) -> Result<Value, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        client(&cfg).ok_or("Not paired")?.cleanup(days.max(1)).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn wake_pc() -> Result<String, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        if cfg.pc_mac_address.is_empty() {
            return Err("The PC's network address for waking isn't known yet".into());
        }
        bridge_core::wol::wake(&cfg.pc_mac_address).map_err(|e| e.to_string())?;
        if let Some(c) = client(&cfg) {
            std::thread::spawn(move || confirm_wake(&c));
        }
        Ok("Wake signal sent — the PC usually needs 15–40 seconds.".into())
    })
    .await
}

/// After "Wake PC": if the PC wasn't answering when the signal went out and answers within 90 s,
/// Wake-on-LAN works; tell the PC (it only sleeps when idle once it knows it can be woken).
fn confirm_wake(c: &AgentClient) {
    if c.health().is_ok() {
        return; // it was awake already: proves nothing
    }
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_secs(3));
        if c.health().is_ok() {
            c.report_woken();
            return;
        }
    }
}

// ---------------------------------------------------------------- AI models on the PC

/// The PC's AI models (Ollama and ComfyUI). `{"supported": false}` for helpers that can't list them.
#[tauri::command]
pub async fn pc_models(refresh: bool) -> Result<Value, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        let c = client(&cfg).ok_or("Not paired")?;
        match c.models(refresh).map_err(|e| e.to_string())? {
            Some(mut v) => {
                v["supported"] = json!(true);
                Ok(v)
            }
            None => Ok(json!({"supported": false})),
        }
    })
    .await
}

/// Start downloading an Ollama model on the PC; it runs as a job (see Live).
#[tauri::command]
pub async fn pc_model_pull(name: String) -> Result<Value, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        client(&cfg).ok_or("Not paired")?.pull_model(name.trim()).map_err(|e| e.to_string())
    })
    .await
}

/// Only after the user confirmed: delete one Ollama model or one ComfyUI model file on the PC.
#[tauri::command]
pub async fn pc_model_delete(kind: String, name: String) -> Result<Value, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        client(&cfg).ok_or("Not paired")?.delete_model(&kind, &name).map_err(|e| e.to_string())
    })
    .await
}

// ---------------------------------------------------------------- GPU warnings

static GPU_WATCH: Mutex<Option<gpuwarn::Watch>> = Mutex::new(None);

fn gpu_thresholds(cfg: &BridgeConfig) -> gpuwarn::Thresholds {
    let temp = if cfg.gpu_warn_temp_c > 0.0 { cfg.gpu_warn_temp_c } else { 85.0 };
    gpuwarn::Thresholds { temp_c: temp, ..Default::default() }
}

/// Fed by the menu bar's status polling (every 5 s): warns once when the PC's graphics card stays
/// too hot or nearly out of memory during a job. No polling of its own.
pub fn observe_gpu(cfg: &BridgeConfig, status: Option<&Value>, gpu: Option<&Value>) {
    let mut g = GPU_WATCH.lock().unwrap();
    if !cfg.gpu_warnings {
        *g = None;
        return;
    }
    let alerts = g.get_or_insert_with(Default::default).observe(
        unix_now(),
        &gpuwarn::Sample::from_pc(status, gpu),
        &gpu_thresholds(cfg),
    );
    drop(g);
    for a in alerts {
        bridge_core::notify::send(&a.title, &a.body);
    }
}

fn gpu_warnings_now(cfg: &BridgeConfig) -> Value {
    if !cfg.gpu_warnings {
        return json!([]);
    }
    let g = GPU_WATCH.lock().unwrap();
    json!(g.as_ref().map(|w| w.active(unix_now(), &gpu_thresholds(cfg))).unwrap_or_default())
}

// ---------------------------------------------------------------- Diagnostics

pub fn check(name: &str, ok: bool, detail: impl Into<String>, fix: &str) -> Value {
    json!({"name": name, "ok": ok, "detail": detail.into(), "fix": if ok { "" } else { fix }})
}

#[tauri::command]
pub async fn run_diagnostics_mac() -> Result<Vec<Value>, String> {
    blocking(|| {
        let cfg = BridgeConfig::load();
        let home = user_home();
        let mut out = vec![];
        let ts = tailscale_status();
        out.push(check("Tailscale installed", ts["installed"] == true, "", "Settings → “Run setup again” → “Connect your computers privately” → “Download Tailscale”."));
        out.push(check("Tailscale connected", ts["running"] == true, "", "Click the Tailscale icon in the menu bar and choose “Connect” / log in."));
        out.push(check("Paired with a PC", cfg.is_paired(), cfg.pc_hostname.clone(), "Settings → “Run setup again” → “Pair with your PC”, then type the code shown on the PC."));
        out.push(check("Pairing key saved on this Mac", secrets::get_token().is_some(), "", "Settings → “Run setup again” → “Pair with your PC” saves a fresh key."));
        let c = client(&cfg);
        let status = c.as_ref().map(|c| c.status());
        let reachable = matches!(status, Some(Ok(_)));
        out.push(check("PC reachable", reachable,
            match &status { Some(Err(e)) => e.to_string(), _ => String::new() },
            "Make sure the PC is switched on, PC Bridge is running there (green icon by the clock), and Tailscale is connected on both computers. If the PC is asleep, press “Wake PC” on the Status screen."));
        if let Some(Ok(s)) = &status {
            for t in ["ffmpeg", "claude"] {
                let fix = if t == "ffmpeg" {
                    "On the PC, open PC Bridge → Settings → Programs and click “Install” next to FFmpeg."
                } else {
                    "On the PC, open PC Bridge → Settings → “Show a pairing code / run setup again” and redo “Set up the worker Claude”."
                };
                out.push(check(&format!("PC has {t}"), s["tools"][t] == true, "", fix));
            }
            let gpu = c.as_ref().and_then(|c| c.gpu().ok()).unwrap_or(Value::Null);
            out.push(check("PC graphics card detected", gpu["available"] == true,
                gpu["gpus"][0]["name"].as_str().unwrap_or("").to_string(),
                "On the PC, install the latest NVIDIA driver (PC Bridge → Settings → “Show a pairing code / run setup again” → “Check your graphics card”)."));
        }
        let st = syncthing::Syncthing::new(cfg.syncthing_api_key.clone());
        out.push(check("Folder syncing running", !cfg.syncthing_api_key.is_empty() && st.alive(), "",
            "Settings → “Run setup again” → “Choose folders to share”, then click “Share these folders” again."));
        for f in &cfg.shared_folders {
            out.push(check(&format!("Shared folder “{}”", f.name), Path::new(&f.mac_path).is_dir(), f.mac_path.clone(),
                "This folder was moved or deleted. Settings → “Run setup again” → “Choose folders to share”: remove it and add it again."));
        }
        out.push(check("Claude Code connected", cc::mcp_installed(&cc::claude_code_config(&home)), "", "Settings → “Reconnect to Claude”."));
        let zshrc = std::fs::read_to_string(home.join(".zshrc")).unwrap_or_default();
        out.push(check("Helper commands on PATH", zshrc.contains(cc::PATH_BEGIN), "", "Settings → “Reconnect to Claude”, then open a new Terminal window."));
        let mem = memory::local_memory();
        out.push(check("Mac memory", mem.pressure != memory::Pressure::Critical,
            format!("{:.1} GB free, pressure {:?}", mem.available_bytes as f64 / (1u64 << 30) as f64, mem.pressure),
            "Your Mac is very short on memory right now. Close apps you aren't using; heavy jobs will automatically go to the PC."));
        Ok(out)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_claude_sessions_older_than_the_setup() {
        assert_eq!(parse_etime("05:07"), Some(307));
        assert_eq!(parse_etime("09:17:40"), Some(9 * 3600 + 17 * 60 + 40));
        assert_eq!(parse_etime("2-01:00:00"), Some(2 * 86400 + 3600));
        assert_eq!(parse_etime("x"), None);
        let ps = "09:17:54 /Applications/Claude.app/Contents/MacOS/Claude\n\
                  09:17:40 /Users/me/Library/Application Support/Claude/claude-code/2.1/x/claude.app/Contents/MacOS/claude\n\
                  00:30 /Users/me/.local/bin/claude\n\
                  01:00:00 /Applications/Claude.app/Contents/Frameworks/Claude\n";
        assert_eq!(count_claude_sessions(ps, 60), (1, true));
        assert_eq!(count_claude_sessions(ps, 10), (2, true));
        assert_eq!(count_claude_sessions(ps, 99_999), (0, false));
    }

    #[test]
    fn keeps_tailscale_connected_but_never_signs_in() {
        assert_eq!(tailscale_fix(None, true), TailscaleFix::OpenApp);
        assert_eq!(tailscale_fix(Some("Stopped"), false), TailscaleFix::Connect);
        assert_eq!(tailscale_fix(Some("Running"), false), TailscaleFix::Nothing);
        assert_eq!(tailscale_fix(Some("NeedsLogin"), false), TailscaleFix::Nothing);
        assert_eq!(tailscale_fix(Some("Starting"), false), TailscaleFix::Nothing);
    }

    const TRANSLOCATED: &str =
        "/private/var/folders/xy/abc123/T/AppTranslocation/0F1E2D3C-4B5A/d/PC Bridge.app/Contents/MacOS/pc-bridge";
    const INSTALLED: &str = "/Applications/PC Bridge.app/Contents/MacOS/pc-bridge";

    #[test]
    fn translocated_app_relaunches_from_applications() {
        // Quarantined Applications copy (the 0.1.2 "Open Anyway" case) and an already clean one.
        assert_eq!(install_fix(TRANSLOCATED, true, true, true), InstallFix::RelaunchFromApplications);
        assert_eq!(install_fix(TRANSLOCATED, false, true, true), InstallFix::RelaunchFromApplications);
    }

    #[test]
    fn translocated_app_without_applications_copy_asks_to_move() {
        assert_eq!(install_fix(TRANSLOCATED, false, false, false), InstallFix::AskToMove);
    }

    #[test]
    fn translocated_new_version_never_starts_an_older_copy_in_applications() {
        // 0.1.3 opened straight from the .dmg while 0.1.2 is in Applications.
        assert_eq!(install_fix(TRANSLOCATED, true, true, false), InstallFix::AskToMove);
        assert_eq!(install_fix(TRANSLOCATED, false, true, false), InstallFix::AskToMove);
    }

    #[test]
    fn reads_the_version_from_info_plist() {
        let plist = "<plist><dict><key>CFBundleName</key><string>PC Bridge</string>\n\
                     <key>CFBundleShortVersionString</key>\n  <string>0.1.3</string></dict></plist>";
        assert_eq!(plist_version(plist).as_deref(), Some("0.1.3"));
        assert_eq!(plist_version("<plist><dict></dict></plist>"), None);
    }

    #[test]
    fn applications_copy_with_download_mark_is_cleaned_in_place() {
        assert_eq!(install_fix(INSTALLED, true, true, true), InstallFix::ClearQuarantine);
        assert_eq!(install_fix(INSTALLED, false, true, true), InstallFix::Nothing);
    }

    #[test]
    fn other_applications_folders_are_left_alone() {
        assert_eq!(
            install_fix("/Users/sam/Applications/PC Bridge.app/Contents/MacOS/pc-bridge", true, false, false),
            InstallFix::Nothing
        );
        assert_eq!(
            install_fix("/Applications/Utilities/PC Bridge.app/Contents/MacOS/pc-bridge", false, false, false),
            InstallFix::Nothing
        );
    }

    #[test]
    fn running_from_downloads_or_the_dmg_asks_to_move() {
        for exe in [
            "/Users/sam/Downloads/PC Bridge.app/Contents/MacOS/pc-bridge",
            "/Volumes/PC Bridge/PC Bridge.app/Contents/MacOS/pc-bridge",
            "/Users/sam/Downloads/Applications/PC Bridge.app/Contents/MacOS/pc-bridge",
        ] {
            assert_eq!(install_fix(exe, false, false, false), InstallFix::AskToMove, "{exe}");
        }
        // A look-alike folder name must not count as /Applications/PC Bridge.app.
        assert_eq!(
            install_fix("/Applications/PC Bridge.app.old/Contents/MacOS/pc-bridge", true, true, true),
            InstallFix::Nothing
        );
    }
}

// ---------------------------------------------------------------- Finder Quick Actions

/// Whether "Encode / Upscale / Transcribe on PC" are in Finder's Quick Actions.
#[tauri::command]
pub fn finder_actions_status() -> Value {
    json!({ "installed": bridge_core::finder::installed(&bridge_core::finder::services_dir()) })
}

/// Only on a click in Settings: write the three Quick Actions, pointing at this app's binary.
#[tauri::command]
pub async fn finder_actions_install() -> Result<String, String> {
    blocking(|| {
        let exe = std::env::current_exe().map_err(|e| format!("couldn't find PC Bridge's own program ({e})"))?;
        bridge_core::finder::install(&bridge_core::finder::services_dir(), &exe)?;
        Ok("Added. Right-click a file in Finder → Quick Actions to use them.".into())
    })
    .await
}

#[tauri::command]
pub async fn finder_actions_remove() -> Result<String, String> {
    blocking(|| {
        let removed = bridge_core::finder::uninstall(&bridge_core::finder::services_dir())?;
        Ok(if removed.is_empty() { "They weren't in Finder.".into() } else { "Removed from Finder.".into() })
    })
    .await
}

// ---------------------------------------------------------------- Job previews

/// A small preview of a finished job's image or video, as a data URL, or `null`. Only files inside
/// the shared folders are read (job outputs live there), so the page can't ask for any file.
#[tauri::command]
pub async fn job_thumbnail(path: String) -> Result<Option<String>, String> {
    blocking(move || {
        let cfg = BridgeConfig::load();
        let mapper = PathMapper::new(cfg.shared_folders.clone(), cfg.pc_root.clone());
        let p = bridge_core::paths::normalize(Path::new(&path));
        if !p.is_absolute() || mapper.mac_to_rel(&p).is_none() {
            return Ok(None);
        }
        Ok(bridge_core::thumbs::thumbnail(&p, &bridge_core::thumbs::cache_dir()))
    })
    .await
}
