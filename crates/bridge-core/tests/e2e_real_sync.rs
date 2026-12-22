// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! The real thing on one computer: the real job engine, the real PC helper and two real Syncthings
//! (a "Mac" and a "PC" folder in a temp folder). Slow, and it needs both programs, so it only runs
//! when asked:
//!
//! ```text
//! PCBRIDGE_TEST_SYNCTHING=~/.pcbridge/syncthing/syncthing PCBRIDGE_TEST_PYTHON=$PWD/agent/.venv/bin/python \
//!   cargo test -p bridge-core --test e2e_real_sync -- --ignored --nocapture
//! ```
#![cfg(unix)]
#![allow(clippy::field_reassign_with_default)]

use bridge_core::client::AgentClient;
use bridge_core::config::{BridgeConfig, SharedFolder};
use bridge_core::router::Target;
use bridge_core::shim::{Capture, Engine};
use bridge_core::syncthing::Syncthing;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const KEY: &str = "test-key";

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn start_syncthing(home: &Path) -> (Kill, Syncthing, u16) {
    let bin = std::env::var("PCBRIDGE_TEST_SYNCTHING").expect("PCBRIDGE_TEST_SYNCTHING");
    let (gui, sync) = (free_port(), free_port());
    let made = Command::new(&bin)
        .args(["generate", "--no-port-probing"])
        .arg(format!("--home={}", home.display()))
        .output()
        .unwrap();
    assert!(made.status.success());
    // Only on this computer: no discovery, no relays, no router changes, no reports.
    let cfg = home.join("config.xml");
    let mut xml = std::fs::read_to_string(&cfg).unwrap();
    xml = xml.replace(
        "<listenAddress>default</listenAddress>",
        &format!("<listenAddress>tcp://127.0.0.1:{sync}</listenAddress>"),
    );
    for off in ["globalAnnounceEnabled", "localAnnounceEnabled", "relaysEnabled", "natEnabled", "crashReportingEnabled"]
    {
        xml = xml.replace(&format!("<{off}>true</{off}>"), &format!("<{off}>false</{off}>"));
    }
    xml = xml.replace("<reconnectionIntervalS>20<", "<reconnectionIntervalS>5<");
    std::fs::write(&cfg, xml).unwrap();
    let child = Command::new(&bin)
        .args(["serve", "--no-browser"])
        .arg(format!("--home={}", home.display()))
        .arg(format!("--gui-address=127.0.0.1:{gui}"))
        .arg(format!("--gui-apikey={KEY}"))
        .env("STNOUPGRADE", "1")
        .env("STMONITORED", "yes") // one process, not a parent that starts it again when killed
        .stdout(std::fs::File::create(home.with_extension("log")).unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut st = Syncthing::new(KEY);
    st.base = format!("http://127.0.0.1:{gui}");
    let child = Kill(child);
    wait_for("Syncthing", 30, || st.alive());
    (child, st, sync)
}

struct Pair {
    dir: tempfile::TempDir,
    engine: Engine,
    mac_st: Syncthing,
    _procs: Vec<Kill>,
}

impl Pair {
    fn mac(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("mac")
    }
    fn pc(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("pc/workspace/w")
    }
    fn start() -> Pair {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (mac, root) = (base.join("mac"), base.join("pc"));
        std::fs::create_dir_all(&mac).unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        let (p1, mac_st, mac_port) = start_syncthing(&base.join("st-mac"));
        let (p2, pc_st, pc_port) = start_syncthing(&base.join("st-pc"));
        // What the job engine talks to (one test in this file at a time, see `one_at_a_time`).
        std::env::set_var("PCBRIDGE_SYNCTHING_URL", &mac_st.base);
        std::env::set_var("PCBRIDGE_HOME", base.join("home"));

        std::fs::write(
            root.join("config/settings.json"),
            serde_json::json!({"syncthing_api_key": KEY, "syncthing_url": pc_st.base}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("config/local_token"), "secret").unwrap();
        let port = free_port();
        let python = std::env::var("PCBRIDGE_TEST_PYTHON").expect("PCBRIDGE_TEST_PYTHON");
        let agent = Command::new(&python)
            // Jobs find this Python first (not PC Bridge's own redirect, if it is on the PATH).
            .env("PATH", format!("{}:/usr/bin:/bin", Path::new(&python).parent().unwrap().display()))
            .args(["-m", "pcbridge_agent", "--host", "127.0.0.1", "--port", &port.to_string(), "--root"])
            .arg(&root)
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../agent"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let agent = Kill(agent);
        let client = AgentClient::new(format!("http://127.0.0.1:{port}"), Some("secret".into()));
        wait_for("the PC helper", 30, || client.status().is_ok());

        // The same calls the app makes when a folder is shared.
        let mac_id = mac_st.device_id().unwrap();
        client
            .post_json(
                "/syncthing/share",
                &serde_json::json!({"mac_device_id": mac_id, "mac_name": "Mac", "folders": ["w"]}),
            )
            .unwrap();
        let pc_id = pc_st.device_id().unwrap();
        pc_st.add_device(&mac_id, "Mac", &[format!("tcp://127.0.0.1:{mac_port}")]).unwrap();
        mac_st.add_device(&pc_id, "PC", &[format!("tcp://127.0.0.1:{pc_port}")]).unwrap();
        mac_st.share_folder("w", &mac, std::slice::from_ref(&pc_id)).unwrap();
        wait_for("the two Syncthings to connect", 60, || mac_st.pc_connected("w") == Some(true));

        let mut cfg = BridgeConfig::default();
        cfg.shared_folders = vec![SharedFolder { mac_path: mac.display().to_string(), name: "w".into() }];
        cfg.pc_root = root.display().to_string();
        cfg.syncthing_api_key = KEY.into();
        cfg.notify_on_fallback = false;
        let engine = Engine {
            cfg,
            client: Some(client),
            history: None,
            mac_mem: None,
            local: |_, _, _| panic!("must run on the PC"),
            wake_timeout: Duration::ZERO,
        };
        Pair { dir, engine, mac_st, _procs: vec![p1, p2, agent] }
    }

    fn run(&self, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut io = Capture::default();
        let r = self.engine.run("python3", &args, &self.mac(), Some(Target::Pc), &mut io);
        println!("exit {} in {:.1}s\n{}{}", r.exit_code, r.seconds, io.stdout, io.stderr);
        assert_eq!(r.exit_code, 0, "{} {}", r.reason, io.stderr);
        io.stdout
    }

    /// Wait until both folders hold the same files and stay that way.
    fn settle(&self) {
        let mut same_since = None;
        wait_for("both folders to match", 180, || {
            if tree(&self.mac()) == tree(&self.pc()) {
                same_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(25)
            } else {
                same_since = None;
                false
            }
        });
        assert_eq!(self.mac_st.pc_connected("w"), Some(true));
    }
}

fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(".st") || name.starts_with(".syncthing") {
                continue;
            }
            if e.path().is_dir() {
                todo.push(e.path());
            } else {
                let text = std::fs::read_to_string(e.path()).unwrap_or_default();
                let rel = e.path().strip_prefix(dir).unwrap().display().to_string();
                out.insert(rel, text.lines().next().unwrap_or("").to_string());
            }
        }
    }
    out
}

/// Writes frames the way a renderer does: each file in several steps, one after another.
/// Always the same size, whatever the label.
fn render_script(label: &str, frames: usize, pause: f64) -> String {
    format!(
        "import os, time\nLABEL = '{label}'\nos.makedirs('frames', exist_ok=True)\nfor i in range({frames}):\n    \
         with open(f'frames/{{i:04}}.txt', 'w') as f:\n        f.write(LABEL + '\\n'); f.flush(); time.sleep({pause})\n        \
         f.write('x' * 50000)\nprint('made', LABEL)\n"
    )
}

static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
#[ignore = "needs Syncthing and Python, see the top of this file"]
fn an_edit_that_keeps_the_size_reaches_the_pc() {
    let _g = one_at_a_time();
    let p = Pair::start();
    std::fs::write(p.mac().join("value.py"), "X = 1\n").unwrap();
    std::fs::write(
        p.mac().join("job.py"),
        "import value\nprint('value', value.X)\nopen('out.txt', 'w').write(str(value.X))\n",
    )
    .unwrap();
    assert!(p.run(&["job.py"]).contains("value 1"));
    p.settle();
    // One digit in a file the script imports, then in the script itself; a job right after each.
    std::fs::write(p.mac().join("value.py"), "X = 2\n").unwrap();
    assert!(p.run(&["job.py"]).contains("value 2"));
    // The result came back too, although it has the size of the old one.
    assert_eq!(std::fs::read_to_string(p.mac().join("out.txt")).unwrap(), "2");
    std::fs::write(
        p.mac().join("job.py"),
        "import value\nprint('VALUE', value.X)\nopen('out.txt', 'w').write(str(value.X))\n",
    )
    .unwrap();
    assert!(p.run(&["job.py"]).contains("VALUE 2"));
}

/// render.py plus exactly these frames, all with this label, and nothing else.
fn assert_frames(p: &Pair, label: &str, frames: usize) {
    for (side, t) in [("Mac", tree(&p.mac())), ("PC", tree(&p.pc()))] {
        let conflicts = t.keys().filter(|k| k.contains("sync-conflict")).count();
        let other = t.iter().filter(|(k, v)| k.starts_with("frames/") && *v != label).count();
        println!("{side}: {} files, {conflicts} conflict copies, {other} old frames", t.len());
        let want: Vec<String> =
            (0..frames).map(|i| format!("frames/{i:04}.txt")).chain(["render.py".to_string()]).collect();
        assert_eq!(t.keys().cloned().collect::<Vec<_>>(), want, "on the {side}");
        assert_eq!(other, 0, "old frames on the {side}");
    }
}

fn delete_then_render(settle_first: bool) {
    let _g = one_at_a_time();
    let p = Pair::start();
    std::fs::write(p.mac().join("render.py"), render_script("old", 120, 0.0)).unwrap();
    p.run(&["render.py"]);
    if settle_first {
        p.settle();
    }
    assert_eq!(tree(&p.mac()).len(), 121);
    // Delete the folder, then at once make half as many frames under the same names.
    std::fs::remove_dir_all(p.mac().join("frames")).unwrap();
    std::fs::write(p.mac().join("render.py"), render_script("new", 60, 0.4)).unwrap();
    p.run(&["render.py"]);
    assert_frames(&p, "new", 60);
    p.settle();
    assert_frames(&p, "new", 60);
}

#[test]
#[ignore = "needs Syncthing and Python, see the top of this file"]
fn deleted_outputs_stay_deleted_and_leave_no_conflict_copies() {
    delete_then_render(true);
}

#[test]
#[ignore = "needs Syncthing and Python, see the top of this file"]
fn outputs_deleted_right_after_the_job_that_made_them() {
    delete_then_render(false);
}

#[test]
#[ignore = "needs Syncthing and Python, see the top of this file"]
fn rendering_over_the_old_files_leaves_no_conflict_copies() {
    let _g = one_at_a_time();
    let p = Pair::start();
    for (label, pause) in [("one", 0.0), ("two", 0.4), ("six", 0.0)] {
        std::fs::write(p.mac().join("render.py"), render_script(label, 50, pause)).unwrap();
        p.run(&["render.py"]);
        assert_frames(&p, label, 50);
    }
    p.settle();
    assert_frames(&p, "six", 50);
}

#[test]
#[ignore = "needs Syncthing and Python, see the top of this file"]
fn a_new_result_on_the_pc_is_never_taken_for_a_deleted_file() {
    let _g = one_at_a_time();
    let p = Pair::start();
    std::fs::write(p.mac().join("job.py"), "print('hi')\n").unwrap();
    std::fs::write(p.mac().join("keep.txt"), "first").unwrap();
    p.run(&["job.py"]);
    p.settle();
    // Deleted here, and then written again by something on the PC. Plus a file this Mac never had.
    std::fs::remove_file(p.mac().join("keep.txt")).unwrap();
    p.mac_st.scan("w", &["keep.txt".into()]).unwrap();
    wait_for("the PC to delete it", 30, || !p.pc().join("keep.txt").exists());
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(p.pc().join("keep.txt"), "second").unwrap();
    std::fs::write(p.pc().join("fresh.txt"), "fresh").unwrap();
    p.run(&["job.py"]);
    assert_eq!(std::fs::read_to_string(p.pc().join("keep.txt")).unwrap(), "second");
    assert!(p.pc().join("fresh.txt").exists());
    p.settle();
    assert_eq!(std::fs::read_to_string(p.mac().join("keep.txt")).unwrap(), "second");
}
