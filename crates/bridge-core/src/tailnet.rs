// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Finding the PC by its Tailscale name when the computer's own name lookup fails.
//!
//! macOS sometimes stops sending `*.ts.net` names to Tailscale (after a VPN, a network change or a
//! Tailscale update). The PC is then connected and one hop away, but every request fails with
//! "can't reach the PC". Tailscale itself still knows the address, so it is asked directly.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an address Tailscale gave is reused before asking again.
const KEEP: Duration = Duration::from_secs(60);

fn is_tailscale_name(host: &str) -> bool {
    host.trim_end_matches('.').to_ascii_lowercase().ends_with(".ts.net")
}

/// The IPv4 address of the device called `host` in `tailscale status --json`. (`tailscale ip <name>`
/// isn't used: it only knows a full name written with a dot at the end, else it asks the same
/// system lookup that just failed.)
fn device_ip(status: &str, host: &str) -> Option<IpAddr> {
    let v: serde_json::Value = serde_json::from_str(status).ok()?;
    let host = host.trim_end_matches('.');
    let device = v["Peer"]
        .as_object()?
        .values()
        .find(|p| p["DNSName"].as_str().is_some_and(|n| n.trim_end_matches('.').eq_ignore_ascii_case(host)))?;
    device["TailscaleIPs"].as_array()?.iter().filter_map(|ip| ip.as_str()?.parse().ok()).find(IpAddr::is_ipv4)
}

fn ask_tailscale(host: &str) -> Option<IpAddr> {
    let known: &[&str] = if cfg!(windows) {
        &[r"C:\Program Files\Tailscale\tailscale.exe"]
    } else {
        &["/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/usr/local/bin/tailscale"]
    };
    let bin = known.iter().find(|p| Path::new(p).exists()).copied().unwrap_or("tailscale");
    let mut c = Command::new(bin);
    // Without TAILSCALE_BE_CLI the Mac app's binary opens its window instead of answering.
    c.args(["status", "--json"]).env("TAILSCALE_BE_CLI", "1").stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let o = c.output().ok()?;
    o.status.success().then(|| device_ip(&String::from_utf8_lossy(&o.stdout), host)).flatten()
}

/// The Tailscale address of a `*.ts.net` name, from Tailscale itself. None for any other name.
pub fn tailscale_ip(host: &str) -> Option<IpAddr> {
    static LAST: Mutex<Option<(String, IpAddr, Instant)>> = Mutex::new(None);
    if !is_tailscale_name(host) {
        return None;
    }
    if let Some((h, ip, at)) = LAST.lock().unwrap().as_ref() {
        if h == host && at.elapsed() < KEEP {
            return Some(*ip);
        }
    }
    let ip = ask_tailscale(host)?;
    *LAST.lock().unwrap() = Some((host.to_string(), ip, Instant::now()));
    Some(ip)
}

fn lookup(
    host: &str,
    system: impl Fn(&str) -> std::io::Result<Vec<SocketAddr>>,
    tailscale: impl Fn(&str) -> Option<IpAddr>,
) -> std::io::Result<Vec<SocketAddr>> {
    match system(host) {
        Ok(found) if !found.is_empty() => Ok(found),
        other => match tailscale(host) {
            Some(ip) => Ok(vec![SocketAddr::new(ip, 0)]),
            None => other,
        },
    }
}

/// Name lookup for the PC client: the system's, then Tailscale's.
pub struct Resolver;

impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let found = tokio::task::spawn_blocking(move || {
                lookup(&host, |h| (h, 0).to_socket_addrs().map(|a| a.collect()), tailscale_ip)
            })
            .await??;
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IP: &str = "100.101.102.103";

    fn fails(_: &str) -> std::io::Result<Vec<SocketAddr>> {
        Err(std::io::Error::other("nodename nor servname provided"))
    }

    #[test]
    fn asks_tailscale_only_when_the_system_lookup_fails() {
        let sys = |_: &str| Ok(vec!["10.0.0.5:0".parse().unwrap()]);
        let found = lookup("pc.tail1.ts.net", sys, |_| panic!("not needed")).unwrap();
        assert_eq!(found[0].ip().to_string(), "10.0.0.5");
        for system in [fails as fn(&str) -> _, |_: &str| Ok(vec![])] {
            let found = lookup("pc.tail1.ts.net", system, |_| IP.parse().ok()).unwrap();
            assert_eq!(found[0].ip().to_string(), IP);
        }
        assert!(lookup("pc.tail1.ts.net", fails, |_| None).is_err());
    }

    #[test]
    fn only_tailscale_names_are_looked_up_there() {
        assert!(is_tailscale_name("PC.tail1.ts.net."));
        assert!(!is_tailscale_name("example.com") && !is_tailscale_name("evil-ts.net"));
        assert_eq!(tailscale_ip("example.com"), None);
    }

    #[test]
    fn finds_the_pc_in_tailscales_device_list() {
        let status = r#"{"Peer": {
            "a": {"DNSName": "", "TailscaleIPs": ["fd7a::1"]},
            "b": {"DNSName": "pc.tail1.ts.net.", "TailscaleIPs": ["fd7a::2", "100.101.102.103"]},
            "c": {"DNSName": "phone.tail1.ts.net.", "TailscaleIPs": ["100.1.1.1"]}}}"#;
        assert_eq!(device_ip(status, "PC.tail1.ts.net").unwrap().to_string(), IP);
        assert_eq!(device_ip(status, "pc.tail1.ts.net.").unwrap().to_string(), IP);
        assert_eq!(device_ip(status, "other.tail1.ts.net"), None);
        assert_eq!(device_ip("not json", "pc.tail1.ts.net"), None);
    }
}
