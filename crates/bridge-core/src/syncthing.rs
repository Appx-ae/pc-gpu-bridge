// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! A private Syncthing instance run by PC Bridge (GUI/API on 127.0.0.1:8385, own home folder),
//! so it never interferes with a Syncthing the user may already run.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

pub const API_ADDR: &str = "127.0.0.1:8385";
/// Never synced. `.git`: two computers writing one repository at once can corrupt it.
/// `.claude`: each computer's own Claude Code settings and session state. The rest are build
/// leftovers that Xcode, Swift, Android Studio, CocoaPods and Turbo rebuild on their own: each build
/// rewrote thousands of them, which kept Syncthing checking files around the clock.
/// Must match agent/pcbridge_agent/syncthing.py:DEFAULT_IGNORES.
pub const IGNORES: &[&str] = &[
    "node_modules",
    ".next",
    ".venv",
    "__pycache__",
    "(?d).DS_Store",
    "*.pcbridge-part",
    ".git",
    ".claude",
    ".build",
    "DerivedData",
    "ios/build",
    "ios/Pods",
    "android/build",
    "android/**/build",
    ".gradle",
    ".kotlin",
    ".cxx",
    ".turbo",
    ".expo",
    "xcuserdata",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
];
/// Seconds Syncthing waits after a change before sending it (its default). Builds and renders
/// change thousands of files in bursts; at 2 s Syncthing re-scanned after every burst. Jobs don't
/// wait for this: before a job runs, PC Bridge sends any input the PC doesn't have yet.
pub const WATCH_DELAY_S: u64 = 10;
/// Full rescans, as a safety net only: the file watcher reports changes as they happen. Rescanning
/// a big folder (100+ GB, ~1 million files) every minute kept both computers busy re-checking
/// files instead of copying new ones; hourly still left it scanning most of the day on ~400,000 files.
pub const RESCAN_S: u64 = 6 * 3600;
/// Most processor cores Syncthing may use at once (it otherwise takes every core while it checks
/// a big folder). Syncthing already runs at low priority; this also caps how much it can take.
pub const MAX_CORES: &str = "2";
/// Small files first: code, configs and scripts reach the PC long before big videos, so a job
/// can start while large media is still copying (Syncthing's default order is random).
pub const PULL_ORDER: &str = "smallestFirst";

/// Overwritten or deleted files go to the folder's `.stversions` bin for 14 days instead of vanishing.
pub fn versioning() -> Value {
    json!({"type": "trashcan", "params": {"cleanoutDays": "14"}})
}

pub fn folder_id(name: &str) -> String {
    let safe: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let safe = safe.trim_matches('-');
    format!("pcbridge-{}", if safe.is_empty() { "shared" } else { safe })
}

/// Where this computer's Syncthing answers. Tests point it at one of their own.
fn base_url() -> String {
    std::env::var("PCBRIDGE_SYNCTHING_URL").unwrap_or_else(|_| format!("http://{API_ADDR}"))
}

fn url_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Unix seconds of a time as Syncthing writes it: `2026-12-22T12:10:21.5+04:00`.
fn unix_time(s: &str) -> Option<f64> {
    let n = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let clock = (n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?) as f64;
    let rest = s.get(19..)?;
    let zone_at = rest.find(['Z', '+', '-'])?;
    let part: f64 = if zone_at > 0 { format!("0{}", &rest[..zone_at]).parse().ok()? } else { 0.0 };
    let zone = &rest[zone_at..];
    let offset = if zone == "Z" {
        0
    } else {
        let secs = zone.get(1..3)?.parse::<i64>().ok()? * 3600 + zone.get(4..6)?.parse::<i64>().ok()? * 60;
        if zone.starts_with('-') {
            -secs
        } else {
            secs
        }
    };
    // Days since 1970, counting years from March so that leap days come last.
    let y = if m <= 2 { y - 1 } else { y };
    let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + day_of_year - 719_468;
    Some((days * 86_400 - offset) as f64 + clock + part)
}

pub struct Syncthing {
    pub api_key: String,
    pub base: String,
    http: reqwest::blocking::Client,
}

impl Syncthing {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self::with_timeout(api_key, Duration::from_secs(10))
    }

    /// For best-effort questions that must give up quickly (some calls are slow on big folders).
    pub fn with_timeout(api_key: impl Into<String>, timeout: Duration) -> Self {
        Self {
            api_key: api_key.into(),
            base: base_url(),
            http: reqwest::blocking::Client::builder().timeout(timeout).build().unwrap(),
        }
    }

    fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut r = self.http.request(method, format!("{}{}", self.base, path)).header("X-API-Key", &self.api_key);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let resp = r.send().map_err(|e| format!("Syncthing isn't responding: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Syncthing error {}", resp.status()));
        }
        let text = resp.text().unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Time the cheapest call Syncthing answers (`/rest/system/ping`), for the health check.
    pub fn ping(&self) -> Probe {
        let t = std::time::Instant::now();
        match self.http.get(format!("{}/rest/system/ping", self.base)).header("X-API-Key", &self.api_key).send() {
            Ok(r) if r.status().is_success() => Probe::Answered(t.elapsed().as_secs_f64()),
            Ok(_) => Probe::Failed,
            // Nothing listens on its address: it isn't running at all.
            Err(e) if e.is_connect() && !e.is_timeout() => Probe::NotRunning,
            Err(_) => Probe::Failed,
        }
    }

    /// Ask Syncthing to quit on its own (it saves its state first).
    pub fn shutdown(&self) -> Result<(), String> {
        self.call(reqwest::Method::POST, "/rest/system/shutdown", None).map(|_| ())
    }

    pub fn alive(&self) -> bool {
        self.device_id().is_ok()
    }

    pub fn device_id(&self) -> Result<String, String> {
        self.call(reqwest::Method::GET, "/rest/system/status", None)?["myID"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| "no device id".into())
    }

    pub fn add_device(&self, id: &str, name: &str, addresses: &[String]) -> Result<(), String> {
        self.call(
            reqwest::Method::PUT,
            &format!("/rest/config/devices/{id}"),
            Some(json!({"deviceID": id, "name": name, "addresses": addresses})),
        )
        .map(|_| ())
    }

    pub fn share_folder(&self, name: &str, path: &Path, devices: &[String]) -> Result<(), String> {
        let id = folder_id(name);
        self.call(
            reqwest::Method::PUT,
            &format!("/rest/config/folders/{id}"),
            Some(json!({
                "id": id, "label": name, "path": path.display().to_string(), "type": "sendreceive",
                "devices": devices.iter().map(|d| json!({"deviceID": d})).collect::<Vec<_>>(),
                "fsWatcherEnabled": true, "fsWatcherDelayS": WATCH_DELAY_S, "rescanIntervalS": RESCAN_S,
                "order": PULL_ORDER,
                "versioning": versioning()
            })),
        )?;
        self.call(reqwest::Method::POST, &format!("/rest/db/ignores?folder={id}"), Some(json!({"ignore": IGNORES})))
            .map(|_| ())
    }

    /// How far the copy of a shared folder to the PC is: (percent, bytes left, files left).
    /// The PC is the only device this private Syncthing talks to.
    pub fn pc_progress(&self, name: &str) -> Option<(f64, u64, u64)> {
        let id = folder_id(name);
        let pc = self.pc_device(name)?;
        let c = self.call(reqwest::Method::GET, &format!("/rest/db/completion?folder={id}&device={pc}"), None).ok()?;
        Some((c["completion"].as_f64()?, c["needBytes"].as_u64().unwrap_or(0), c["needItems"].as_u64().unwrap_or(0)))
    }

    /// The PC's device id for a shared folder (the device that isn't this Mac).
    fn pc_device(&self, name: &str) -> Option<String> {
        let cfg = self.call(reqwest::Method::GET, &format!("/rest/config/folders/{}", folder_id(name)), None).ok()?;
        let me = self.device_id().ok()?;
        cfg["devices"].as_array()?.iter().filter_map(|d| d["deviceID"].as_str()).find(|d| *d != me).map(String::from)
    }

    /// Whether this Mac's Syncthing is connected to the PC right now (`None`: couldn't tell).
    pub fn pc_connected(&self, name: &str) -> Option<bool> {
        let pc = self.pc_device(name)?;
        self.call(reqwest::Method::GET, "/rest/system/connections", None).ok()?["connections"][&pc]["connected"]
            .as_bool()
    }

    /// A few of the files the PC still needs from a folder (paths inside it).
    pub fn pc_waiting_on(&self, name: &str, count: usize) -> Option<Vec<String>> {
        let pc = self.pc_device(name)?;
        let r = self
            .call(
                reqwest::Method::GET,
                &format!("/rest/db/remoteneed?folder={}&device={pc}&page=1&perpage={count}", folder_id(name)),
                None,
            )
            .ok()?;
        Some(r["files"].as_array()?.iter().filter_map(|f| f["name"].as_str()).take(count).map(String::from).collect())
    }

    /// Look at these places in a shared folder now (paths inside it, `""` = all of it) and wait until
    /// that is done, instead of leaving it to the file watcher (up to a minute for deletions).
    pub fn scan(&self, name: &str, subs: &[String]) -> Result<(), String> {
        let mut url = format!("/rest/db/scan?folder={}", folder_id(name));
        for s in subs.iter().filter(|s| !s.is_empty()) {
            url.push_str(&format!("&sub={}", url_escape(s)));
        }
        self.call(reqwest::Method::POST, &url, None).map(|_| ())
    }

    /// When a file (path inside the shared folder) was deleted on this Mac, in Unix seconds.
    /// `None`: it wasn't, or Syncthing never knew the file.
    pub fn deleted_at(&self, name: &str, file: &str) -> Option<f64> {
        let url = format!("/rest/db/file?folder={}&file={}", folder_id(name), url_escape(file));
        let f = self.call(reqwest::Method::GET, &url, None).ok()?;
        if f["local"]["deleted"].as_bool()? {
            unix_time(f["local"]["modified"].as_str()?)
        } else {
            None
        }
    }

    /// Per-folder sync completion (0–100) as reported by Syncthing.
    pub fn completion(&self, name: &str) -> Option<f64> {
        self.call(reqwest::Method::GET, &format!("/rest/db/completion?folder={}", folder_id(name)), None)
            .ok()?
            .get("completion")?
            .as_f64()
    }
}

// ---------------------------------------------------------------- health check

/// An answer slower than this (seconds) counts as slow.
pub const SLOW_SECS: f64 = 5.0;
/// Failed checks in a row before Syncthing counts as not answering (one miss is often just a busy moment).
pub const FAILS_FOR_NOT_ANSWERING: u32 = 3;
/// How long one check waits for an answer: longer than [`SLOW_SECS`], so slow can be told from down.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// What one health check found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Probe {
    /// Answered after this many seconds.
    Answered(f64),
    /// Timed out or gave an error.
    Failed,
    /// Nothing listens on its address.
    NotRunning,
}

impl Probe {
    /// The PC helper's `/sync/health` answer; None when it has nothing to check (not set up).
    pub fn from_pc(v: &Value) -> Option<Probe> {
        match v["state"].as_str()? {
            "answered" => Some(Probe::Answered(v["secs"].as_f64().unwrap_or(0.0))),
            "failed" => Some(Probe::Failed),
            "not_running" => Some(Probe::NotRunning),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Ok,
    Slow,
    NotAnswering,
    NotRunning,
}

/// Turns checks into a state: ok / slow (answered in more than 5 s) / not answering (3 failed
/// checks in a row) / not running. Until the third failure the last known state stays.
#[derive(Debug, Default, Clone)]
pub struct HealthTracker {
    fails: u32,
    state: Option<Health>,
    last_secs: Option<f64>,
}

impl HealthTracker {
    pub fn observe(&mut self, p: Probe) -> Option<Health> {
        match p {
            Probe::Answered(s) => {
                self.fails = 0;
                self.last_secs = Some(s);
                self.state = Some(if s > SLOW_SECS { Health::Slow } else { Health::Ok });
            }
            Probe::NotRunning => {
                self.fails = 0;
                self.last_secs = None;
                self.state = Some(Health::NotRunning);
            }
            Probe::Failed => {
                self.fails += 1;
                if self.fails >= FAILS_FOR_NOT_ANSWERING {
                    self.last_secs = None;
                    self.state = Some(Health::NotAnswering);
                }
            }
        }
        self.state
    }

    pub fn state(&self) -> Option<Health> {
        self.state
    }

    /// `{"state": "slow", "secs": 7.2}`, or null before anything is known.
    pub fn to_json(&self) -> Value {
        match self.state {
            Some(s) => json!({"state": s, "secs": self.last_secs}),
            None => Value::Null,
        }
    }
}

pub fn home() -> PathBuf {
    crate::config::home_dir().join("syncthing")
}

pub fn binary_path() -> PathBuf {
    home().join(if cfg!(windows) { "syncthing.exe" } else { "syncthing" })
}

/// Download the official Syncthing release for macOS (universal) into ~/.pcbridge/syncthing.
pub fn download_macos() -> Result<PathBuf, String> {
    let bin = binary_path();
    if bin.exists() {
        return Ok(bin);
    }
    std::fs::create_dir_all(home()).map_err(|e| e.to_string())?;
    let http = reqwest::blocking::Client::builder()
        .user_agent(crate::origin::user_agent())
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;
    let rel: Value = http
        .get("https://api.github.com/repos/syncthing/syncthing/releases/latest")
        .send()
        .and_then(|r| r.json())
        .map_err(|e| format!("Couldn't check the Syncthing download: {e}"))?;
    let asset = rel["assets"]
        .as_array()
        .and_then(|a| {
            a.iter().find(|x| {
                let n = x["name"].as_str().unwrap_or("");
                n.contains("macos-universal") && n.ends_with(".zip")
            })
        })
        .ok_or("Couldn't find the Syncthing download for Mac")?;
    let url = asset["browser_download_url"].as_str().unwrap_or_default();
    let bytes = http.get(url).send().and_then(|r| r.bytes()).map_err(|e| format!("Download failed: {e}"))?;
    let zip = home().join("syncthing.zip");
    std::fs::write(&zip, &bytes).map_err(|e| e.to_string())?;
    let out = home().join("extract");
    let st = Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(&out).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("Couldn't unpack Syncthing".into());
    }
    let found = std::fs::read_dir(&out)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|d| d.path().join("syncthing"))
        .find(|p| p.exists())
        .ok_or("Syncthing program not found in the download")?;
    std::fs::rename(found, &bin).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(out);
    let _ = std::fs::remove_file(zip);
    Ok(bin)
}

/// Start Syncthing in the background with our fixed API key and address.
pub fn start(bin: &Path, data_home: &Path, api_key: &str) -> Result<Child, String> {
    std::fs::create_dir_all(data_home).map_err(|e| e.to_string())?;
    Command::new(bin)
        .arg("serve")
        .arg("--no-browser")
        .arg(format!("--home={}", data_home.display()))
        .arg(format!("--gui-address={API_ADDR}"))
        .arg(format!("--gui-apikey={api_key}"))
        .arg(format!("--logfile={}", data_home.with_file_name("syncthing.log").display()))
        .env("STNOUPGRADE", "1")
        .env("GOMAXPROCS", MAX_CORES)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Couldn't start Syncthing: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{unix_time, url_escape, Health, HealthTracker, Probe};
    use serde_json::json;

    #[test]
    fn times_and_names_in_syncthings_format() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(unix_time("2023-11-15T02:13:20+04:00"), Some(1_700_000_000.0));
        assert_eq!(unix_time("2023-11-14T16:43:20.25-05:30"), Some(1_700_000_000.25));
        assert_eq!(unix_time("2024-02-29T00:00:00Z"), Some(1_709_164_800.0));
        assert_eq!(unix_time("0001-01-01"), None);
        assert_eq!(unix_time("soon"), None);
        assert_eq!(url_escape("a b/é&c.txt"), "a%20b/%C3%A9%26c.txt");
    }

    #[test]
    fn health_rules() {
        let mut t = HealthTracker::default();
        assert_eq!(t.to_json(), serde_json::Value::Null);
        assert_eq!(t.observe(Probe::Failed), None, "one miss says nothing yet");
        assert_eq!(t.observe(Probe::Answered(0.2)), Some(Health::Ok));
        assert_eq!(t.observe(Probe::Answered(5.0)), Some(Health::Ok));
        assert_eq!(t.observe(Probe::Answered(7.5)), Some(Health::Slow));
        assert_eq!(t.to_json(), json!({"state": "slow", "secs": 7.5}));
        // Two failures keep the last state; the third in a row is "not answering".
        assert_eq!(t.observe(Probe::Failed), Some(Health::Slow));
        assert_eq!(t.observe(Probe::Failed), Some(Health::Slow));
        assert_eq!(t.observe(Probe::Failed), Some(Health::NotAnswering));
        assert_eq!(t.to_json(), json!({"state": "not_answering", "secs": null}));
        assert_eq!(t.observe(Probe::Answered(1.0)), Some(Health::Ok));
        // An answer in between starts the count again.
        t.observe(Probe::Failed);
        t.observe(Probe::Failed);
        t.observe(Probe::Answered(1.0));
        assert_eq!(t.observe(Probe::Failed), Some(Health::Ok));
        assert_eq!(t.observe(Probe::NotRunning), Some(Health::NotRunning));
        assert_eq!(t.observe(Probe::Failed), Some(Health::NotRunning));
    }

    #[test]
    fn reads_the_pc_helpers_answer() {
        assert_eq!(Probe::from_pc(&json!({"state": "answered", "secs": 0.4})), Some(Probe::Answered(0.4)));
        assert_eq!(Probe::from_pc(&json!({"state": "failed", "error": "x"})), Some(Probe::Failed));
        assert_eq!(Probe::from_pc(&json!({"state": "not_running"})), Some(Probe::NotRunning));
        assert_eq!(Probe::from_pc(&json!({"state": "not_set_up"})), None);
        assert_eq!(Probe::from_pc(&json!({})), None);
    }

    #[test]
    fn nothing_listening_is_not_running() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        // Windows takes about 2 s to refuse a closed port, so give it longer than that.
        let mut st = super::Syncthing::with_timeout("k", std::time::Duration::from_secs(6));
        st.base = format!("http://127.0.0.1:{port}");
        assert_eq!(st.ping(), Probe::NotRunning);
    }

    #[test]
    fn folder_ids_match_agent() {
        // Must match agent/pcbridge_agent/syncthing.py:folder_id
        assert_eq!(super::folder_id("My Videos"), "pcbridge-my-videos");
        assert_eq!(super::folder_id("???"), "pcbridge-shared");
    }

    #[test]
    fn ignores_match_agent() {
        let py = include_str!("../../../agent/pcbridge_agent/syncthing.py");
        let start = py.find("DEFAULT_IGNORES = [").unwrap();
        let block = &py[start..start + py[start..].find("\n]").unwrap()];
        let agent: Vec<&str> =
            block.lines().skip(1).filter_map(|l| l.trim().strip_prefix('"')?.split('"').next()).collect();
        assert_eq!(agent, super::IGNORES);
    }
}
