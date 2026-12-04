// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Mac-side settings stored in `~/.pcbridge/config.json`. The auth token is NOT stored here: it
//! lives in its own private file (see [`crate::secrets`]).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SharedFolder {
    /// Absolute folder on the Mac, e.g. `/Users/me/Videos`.
    pub mac_path: String,
    /// Folder name inside `PCBridge\workspace\` on the PC, e.g. `Videos`.
    pub name: String,
}

/// A second (third…) PC paired with this Mac. The top-level `pc_*` fields stay "the main PC";
/// its pairing key lives in its own private file (see [`crate::secrets::extra_token_path`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExtraPc {
    /// Stable id made when it was added; names its key file.
    pub id: String,
    /// The PC's own name, as it reported when pairing.
    pub name: String,
    /// Tailscale name or IP.
    pub host: String,
    pub port: u16,
    /// For Wake-on-LAN.
    pub mac_address: String,
    /// PC root as reported during pairing, e.g. `D:\PCBridge`.
    pub root: String,
    /// Off: kept paired but never sent jobs.
    pub enabled: bool,
}

impl Default for ExtraPc {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            port: 8765,
            mac_address: String::new(),
            root: r"D:\PCBridge".into(),
            enabled: true,
        }
    }
}

impl ExtraPc {
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// Name to show: the PC's own name, else its address.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.host
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BridgeConfig {
    /// Tailscale name or IP of the PC, e.g. `gaming-pc` or `100.101.102.103`.
    pub pc_host: String,
    pub port: u16,
    /// PC root as reported during pairing, e.g. `D:\PCBridge`.
    pub pc_root: String,
    pub pc_hostname: String,
    /// Ethernet MAC address of the PC, used for Wake-on-LAN.
    pub pc_mac_address: String,
    pub shared_folders: Vec<SharedFolder>,
    /// Master switch: when false every shim runs locally.
    pub redirect_enabled: bool,
    /// With redirecting on: send every heavy job to the PC, even when the Mac would be quicker
    /// (the "PC" choice of the Auto / PC / Mac switch). Light commands still run on the Mac.
    pub always_pc: bool,
    /// Measured Mac<->PC throughput in megabits per second.
    pub measured_mbps: f64,
    /// Seconds to wait for outputs to appear via Syncthing before pulling directly.
    pub sync_wait_secs: u64,
    pub notify_on_fallback: bool,
    /// Show a Mac notification when a PC job that took a while (a minute or more) finishes.
    pub notify_on_finish: bool,
    /// The app version whose "What's new" the user has seen (empty on a fresh install).
    pub seen_version: String,
    pub setup_complete: bool,
    pub wizard_step: u32,
    /// API key for PC Bridge's private Syncthing instance on this Mac.
    pub syncthing_api_key: String,
    /// Stable id for this Mac, sent when pairing so the PC replaces (not duplicates) its entry.
    pub device_id: String,
    /// Notify when the PC's graphics card runs too hot or out of memory during a job.
    pub gpu_warnings: bool,
    /// GPU temperature (°C) that counts as too hot.
    pub gpu_warn_temp_c: f64,
    /// More PCs besides the main one. Left out of the file while empty, so a one-PC config file
    /// stays exactly as it was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_pcs: Vec<ExtraPc>,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            pc_host: String::new(),
            port: 8765,
            pc_root: r"D:\PCBridge".into(),
            pc_hostname: String::new(),
            pc_mac_address: String::new(),
            shared_folders: vec![],
            redirect_enabled: true,
            always_pc: false,
            measured_mbps: 300.0,
            sync_wait_secs: 3,
            notify_on_fallback: true,
            notify_on_finish: true,
            seen_version: String::new(),
            setup_complete: false,
            wizard_step: 0,
            syncthing_api_key: String::new(),
            device_id: String::new(),
            gpu_warnings: true,
            gpu_warn_temp_c: 85.0,
            extra_pcs: vec![],
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("PCBRIDGE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".pcbridge"))
}

impl BridgeConfig {
    pub fn path() -> PathBuf {
        home_dir().join("config.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).unwrap())
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.pc_host, self.port)
    }

    pub fn is_paired(&self) -> bool {
        !self.pc_host.is_empty()
    }

    /// Extra PCs that may be sent jobs (paired and switched on).
    pub fn enabled_extra_pcs(&self) -> impl Iterator<Item = &ExtraPc> {
        self.extra_pcs.iter().filter(|p| p.enabled && !p.host.is_empty())
    }

    /// Name of the main PC for lists: its own name, else its address.
    pub fn main_pc_label(&self) -> &str {
        if self.pc_hostname.is_empty() {
            &self.pc_host
        } else {
            &self.pc_hostname
        }
    }

    /// This config with `pc` in the main PC's place, so everything that talks to "the PC" (paths,
    /// wake-up, the client) talks to that one. The extra list is kept, so it still counts as a
    /// several-PC setup.
    pub fn for_extra_pc(&self, pc: &ExtraPc) -> BridgeConfig {
        let mut c = self.clone();
        c.pc_host = pc.host.clone();
        c.port = pc.port;
        c.pc_root = pc.root.clone();
        c.pc_hostname = pc.label().to_string();
        c.pc_mac_address = pc.mac_address.clone();
        c
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.json");
        let mut c = BridgeConfig::default();
        c.pc_host = "pc".into();
        c.shared_folders.push(SharedFolder { mac_path: "/Users/a/Videos".into(), name: "Videos".into() });
        c.save_to(&p).unwrap();
        let back = BridgeConfig::load_from(&p);
        assert_eq!(back.pc_host, "pc");
        assert_eq!(back.shared_folders, c.shared_folders);
        assert_eq!(back.base_url(), "http://pc:8765");
        assert!(BridgeConfig::load_from(&dir.path().join("missing.json")).pc_host.is_empty());
        // Configs written before GPU warnings existed get them switched on.
        std::fs::write(&p, r#"{"pc_host": "pc"}"#).unwrap();
        let old = BridgeConfig::load_from(&p);
        assert!(old.gpu_warnings);
        assert_eq!(old.gpu_warn_temp_c, 85.0);
        assert!(old.extra_pcs.is_empty());
    }

    /// A config file as one-PC versions write it today.
    const ONE_PC_FILE: &str = r#"{
  "pc_host": "gaming-pc",
  "port": 8765,
  "pc_root": "D:\\PCBridge",
  "pc_hostname": "GAMING-PC",
  "pc_mac_address": "aa:bb:cc:dd:ee:ff",
  "shared_folders": [
    {
      "mac_path": "/Users/a/Videos",
      "name": "Videos"
    }
  ],
  "redirect_enabled": true,
  "always_pc": false,
  "measured_mbps": 412.5,
  "sync_wait_secs": 3,
  "notify_on_fallback": true,
  "notify_on_finish": true,
  "seen_version": "0.1.13",
  "setup_complete": true,
  "wizard_step": 7,
  "syncthing_api_key": "k",
  "device_id": "d",
  "gpu_warnings": true,
  "gpu_warn_temp_c": 85.0
}"#;

    #[test]
    fn one_pc_file_loads_and_saves_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(&p, ONE_PC_FILE).unwrap();
        let c = BridgeConfig::load_from(&p);
        assert_eq!(c.pc_host, "gaming-pc");
        assert!(c.extra_pcs.is_empty());
        c.save_to(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), ONE_PC_FILE);
    }

    #[test]
    fn extra_pcs_round_trip_and_stand_in_for_the_main_pc() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(&p, ONE_PC_FILE).unwrap();
        let mut c = BridgeConfig::load_from(&p);
        c.extra_pcs.push(ExtraPc {
            id: "x1".into(),
            name: "STUDIO".into(),
            host: "studio-pc".into(),
            mac_address: "11:22:33:44:55:66".into(),
            root: r"E:\PCBridge".into(),
            ..Default::default()
        });
        c.save_to(&p).unwrap();
        let back = BridgeConfig::load_from(&p);
        assert_eq!(back.extra_pcs, c.extra_pcs);
        assert_eq!(back.enabled_extra_pcs().count(), 1);
        // A file with an extra PC missing newer fields still loads, switched on.
        std::fs::write(&p, r#"{"pc_host": "pc", "extra_pcs": [{"id": "a", "host": "b"}]}"#).unwrap();
        let partial = BridgeConfig::load_from(&p);
        assert!(partial.extra_pcs[0].enabled);
        assert_eq!(partial.extra_pcs[0].port, 8765);
        assert_eq!(partial.extra_pcs[0].label(), "b");

        let e = c.for_extra_pc(&c.extra_pcs[0]);
        assert_eq!(e.base_url(), "http://studio-pc:8765");
        assert_eq!((e.pc_root.as_str(), e.pc_hostname.as_str()), (r"E:\PCBridge", "STUDIO"));
        assert_eq!(e.pc_mac_address, "11:22:33:44:55:66");
        assert_eq!(e.shared_folders, c.shared_folders);
        // Removing the last extra PC writes the one-PC file again.
        c.extra_pcs.clear();
        c.save_to(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), ONE_PC_FILE);
    }
}
