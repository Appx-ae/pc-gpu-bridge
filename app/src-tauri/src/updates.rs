// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Automatic updates. The app checks GitHub releases for a newer signed version (`latest.json`)
//! a couple of minutes after start and then every hour, and downloads it. It restarts into it by
//! itself only while no PC job is running and its window is closed or nobody is at the computer;
//! otherwise it says once that the update is ready.
//! Every update is signed with the project's key; unsigned or tampered downloads are refused.

use crate::news::Memory;
use bridge_core::client::AgentClient;
use bridge_core::config::BridgeConfig;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(120);
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How often to look whether a waiting update can go in now.
const LOOK_AGAIN: Duration = Duration::from_secs(20);

/// A downloaded update. `package` is empty for a pretend one (development builds only).
struct Ready {
    version: String,
    package: Option<(Update, Vec<u8>)>,
}

#[derive(Default)]
struct Waiting {
    ready: Option<Ready>,
    /// Someone chose to restart.
    wanted: bool,
}

#[derive(Default)]
pub struct Updates(Mutex<Waiting>);

impl Updates {
    fn version(&self) -> Option<String> {
        self.0.lock().unwrap().ready.as_ref().map(|r| r.version.clone())
    }
}

/// Don't restart while the PC has work. On the PC the helper would stop with the app; on the Mac
/// the job's command would lose the app it came from. Running jobs, installs and jobs still
/// waiting in the queue all count.
fn is_busy() -> bool {
    if crate::util::Working::any() {
        return true;
    }
    let pcs = if cfg!(windows) {
        crate::win::local_client().into_iter().collect()
    } else {
        crate::mac::all_clients(&BridgeConfig::load())
    };
    any_has_work(&pcs)
}

/// Asks all at once, so PCs that are off cost one wait together.
fn any_has_work(pcs: &[AgentClient]) -> bool {
    std::thread::scope(|s| {
        let asked: Vec<_> = pcs.iter().map(|c| s.spawn(|| c.status().is_ok_and(|s| has_work(&s)))).collect();
        asked.into_iter().any(|a| a.join().unwrap_or(false))
    })
}

fn has_work(status: &Value) -> bool {
    status["running"].as_array().is_some_and(|r| !r.is_empty()) || status["waiting"].as_u64().unwrap_or(0) > 0
}

#[derive(Debug, PartialEq)]
enum Step {
    Install,
    /// Say that it is ready: someone may be using the open window, so nothing restarts by itself.
    Tell,
    /// The PC has work.
    Wait,
}

fn next_step(busy: bool, in_use: bool, wanted: bool) -> Step {
    match (busy, wanted || !in_use) {
        (true, _) => Step::Wait,
        (false, true) => Step::Install,
        (false, false) => Step::Tell,
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    if cfg!(debug_assertions) {
        eprintln!("[notification] {title}: {body}");
    }
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Tell the tray menu and the windows which version waits, if any.
fn changed(app: &AppHandle) {
    let version = app.state::<Updates>().version();
    crate::tray::show_update(app, version.clone());
    let _ = app.emit("update-ready", version);
}

/// Look for a newer version and download it, unless that one is already waiting.
async fn fetch(app: &AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let found = updater.check().await.map_err(|e| format!("Couldn't check for updates: {e}"))?;
    let Some(update) = found else { return Ok(None) };
    let version = update.version.clone();
    if app.state::<Updates>().version().as_ref() != Some(&version) {
        let bytes =
            update.download(|_, _| {}, || {}).await.map_err(|e| format!("Couldn't download version {version}: {e}"))?;
        app.state::<Updates>().0.lock().unwrap().ready =
            Some(Ready { version: version.clone(), package: Some((update, bytes)) });
        changed(app);
    }
    Ok(Some(version))
}

/// Do what can be done now with a waiting update. Asks the PC, so never on the main thread.
fn settle(app: &AppHandle) -> Result<Step, String> {
    let updates = app.state::<Updates>();
    if updates.version().is_none() {
        return Ok(Step::Wait);
    }
    // Asked before taking the lock: the window answers on the main thread, which may want the lock.
    let open = app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false));
    let busy = is_busy();
    let in_use = open && !crate::away::nobody_here();
    let mut w = updates.0.lock().unwrap();
    let Some(version) = w.ready.as_ref().map(|r| r.version.clone()) else { return Ok(Step::Wait) };
    let memory = app.state::<Memory>();
    let step = next_step(busy, in_use, w.wanted);
    match step {
        Step::Wait => {}
        Step::Tell => {
            drop(w);
            if memory.tell_once(&format!("ready:{version}")) {
                notify(
                    app,
                    &format!("PC Bridge {version} is ready"),
                    "Choose Restart to update in PC Bridge, or leave it: it updates by itself when nobody is using this computer.",
                );
            }
        }
        Step::Install => {
            let wanted = std::mem::take(&mut w.wanted);
            let ready = w.ready.take();
            drop(w);
            let reopen = wanted || open;
            memory.set_reopen(Some(reopen));
            let Some((update, bytes)) = ready.and_then(|r| r.package) else {
                eprintln!("[pretend] restarting into {version}, window open afterwards: {reopen}");
                changed(app);
                return Ok(step);
            };
            if let Err(e) = update.install(bytes) {
                memory.set_reopen(None);
                changed(app);
                return Err(format!("Couldn't install version {version}: {e}"));
            }
            app.restart();
        }
    }
    Ok(step)
}

/// Someone chose "Restart to update". While the PC has work, the restart follows after it.
fn restart(app: &AppHandle) -> Result<bool, String> {
    {
        let updates = app.state::<Updates>();
        let mut w = updates.0.lock().unwrap();
        w.wanted = w.ready.is_some();
    }
    Ok(settle(app)? != Step::Wait)
}

/// The same from the tray menu, where only a notification can answer.
pub fn restart_from_tray(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || match restart(&app) {
        Ok(true) => {}
        Ok(false) => {
            notify(&app, "PC Bridge", "The PC is still working. PC Bridge restarts and updates right after that.")
        }
        Err(e) => notify(&app, "PC Bridge", &e),
    });
}

/// After an update that nobody saw happen, say so once.
pub fn say_updated(app: &AppHandle) {
    let version = env!("CARGO_PKG_VERSION");
    if crate::mac::has_news() && app.state::<Memory>().tell_once(&format!("updated:{version}")) {
        notify(app, &format!("PC Bridge updated to {version}"), "Open PC Bridge to see what is new.");
    }
}

/// Background checks (started from `setup`). A development build never replaces itself; there,
/// PCBRIDGE_FAKE_UPDATE=9.9.9 pretends that this version was downloaded.
pub fn spawn_auto_update(app: AppHandle) {
    let pretend = std::env::var("PCBRIDGE_FAKE_UPDATE").ok();
    if cfg!(debug_assertions) && pretend.is_none() {
        return;
    }
    std::thread::spawn(move || {
        let mut next_check = Instant::now() + FIRST_CHECK;
        if cfg!(debug_assertions) {
            std::thread::sleep(Duration::from_secs(3));
            app.state::<Updates>().0.lock().unwrap().ready = pretend.map(|version| Ready { version, package: None });
            changed(&app);
        }
        loop {
            if !cfg!(debug_assertions) && Instant::now() >= next_check {
                next_check = Instant::now() + EVERY;
                if let Err(e) = tauri::async_runtime::block_on(fetch(&app)) {
                    eprintln!("PC Bridge: {e}");
                }
            }
            if let Err(e) = settle(&app) {
                eprintln!("PC Bridge: {e}");
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    });
}

/// Settings → "Check for updates": downloads what it finds. The restart is a separate click.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Value, String> {
    let version = fetch(&app).await?;
    Ok(json!({"available": version.is_some(), "current": app.package_info().version.to_string(), "version": version}))
}

/// The version that waits for a restart.
#[tauri::command]
pub fn update_ready(app: AppHandle) -> Option<String> {
    app.state::<Updates>().version()
}

/// False while the PC has work: the restart then follows by itself.
#[tauri::command]
pub async fn restart_to_update(app: AppHandle) -> Result<bool, String> {
    crate::util::blocking(move || restart(&app)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_only_when_nobody_is_disturbed() {
        assert_eq!(next_step(false, false, false), Step::Install);
        assert_eq!(next_step(false, true, false), Step::Tell);
        assert_eq!(next_step(false, true, true), Step::Install);
        for (in_use, wanted) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(next_step(true, in_use, wanted), Step::Wait);
        }
    }

    #[test]
    fn an_install_by_the_app_itself_is_work() {
        let working = crate::util::Working::start();
        assert!(is_busy());
        drop(working);
        assert!(!crate::util::Working::any());
    }

    #[test]
    fn running_and_waiting_jobs_are_work() {
        assert!(has_work(&json!({"running": [{"name": "ffmpeg"}], "waiting": 0})));
        assert!(has_work(&json!({"running": [], "waiting": 2})));
        assert!(!has_work(&json!({"running": [], "waiting": 0})));
        assert!(!has_work(&json!({})));
    }

    /// A PC that answers one question with this status.
    fn pc(status: &'static str) -> AgentClient {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{status}",
                status.len()
            );
        });
        AgentClient::new(url, None)
    }

    #[test]
    fn a_job_on_any_pc_is_work() {
        const IDLE: &str = r#"{"running": [], "waiting": 0}"#;
        assert!(any_has_work(&[pc(IDLE), pc(r#"{"running": [{"name": "blender"}], "waiting": 0}"#)]));
        assert!(!any_has_work(&[pc(IDLE), pc(IDLE)]));
        assert!(!any_has_work(&[]));
    }
}
