// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Making the PC's copy of a job's folder match this Mac's right before the job starts, without
//! waiting for the folder copy (Syncthing): files deleted here go away there, and files edited here
//! are sent, also when the edit didn't change their size.

use crate::client::{AgentClient, ClientError};
use crate::prepare::LocalFile;
use crate::syncthing::Syncthing;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Two copies with the same size and modified time are the same file. The time gets rounded a
/// little on its way to the other computer.
const SAME_TIME_S: f64 = 0.01;
/// How long the folder copy gets to delete files on the PC before PC Bridge has them removed.
const DELETE_WAIT: Duration = Duration::from_secs(8);

/// What the PC has in a folder.
#[derive(Debug, Default)]
pub struct PcFiles {
    /// PC-relative path -> (size, modified time).
    pub files: std::collections::HashMap<String, (u64, f64)>,
    /// False: more files than the PC lists.
    pub complete: bool,
    /// How many seconds the PC's clock is ahead of this Mac's (negative: behind).
    pub clock_ahead: f64,
}

/// Whether the PC's copy (size, modified time) is this exact version of the file.
pub fn same_file(size: u64, mtime: Option<f64>, pc: (u64, f64)) -> bool {
    size == pc.0 && mtime.is_some_and(|t| (t - pc.1).abs() <= SAME_TIME_S)
}

/// Whether something on the PC (a job, usually) wrote its copy after `mac_changed`. When the two
/// clocks differ too much to be sure, the answer is no.
fn pc_is_newer(pc_mtime: f64, clock_ahead: f64, mac_changed: f64) -> bool {
    pc_mtime.min(pc_mtime - clock_ahead) > mac_changed
}

fn sha256(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Run `f` for every item on a few threads, keeping the order of the answers.
fn on_threads<T: Sync, R: Send>(threads: usize, items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, R)>> = Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..threads.min(items.len()) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                done.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// Which of this Mac's files (with their PC-relative path) the PC needs.
#[derive(Debug, Default, PartialEq)]
pub struct ToSend {
    pub send: Vec<String>,
    /// Changed on both sides, last on the PC: left alone there (the folder copy brings them here).
    pub newer_on_pc: Vec<String>,
}

/// Compare with the PC. Same-size files whose times differ are settled by their contents: a big
/// video that only got a new date isn't sent again, and a one-digit edit isn't missed.
pub fn compare(client: &AgentClient, local: &[(String, &LocalFile)], pc: &PcFiles) -> Result<ToSend, ClientError> {
    let mut out = ToSend::default();
    let mut unsure = vec![];
    let mut changed = vec![];
    for (rel, f) in local {
        match pc.files.get(rel) {
            None => out.send.push(rel.clone()),
            Some(&p) if same_file(f.size, f.mtime, p) => {}
            Some(&(size, _)) if size == f.size => unsure.push((rel, *f)),
            Some(_) => changed.push((rel.clone(), *f)),
        }
    }
    if !unsure.is_empty() {
        let hashed: Vec<(String, f64, String)> = on_threads(4, &unsure, |(rel, f)| {
            // A file that can't be read now fails later, with a clear message, when it is sent.
            ((*rel).clone(), f.mtime.unwrap_or(0.0), sha256(&f.path).unwrap_or_default())
        });
        let different: HashSet<String> = client.verify_files(&hashed)?.into_iter().collect();
        changed.extend(unsure.into_iter().filter(|(rel, _)| different.contains(*rel)).map(|(r, f)| (r.clone(), f)));
    }
    for (rel, f) in changed {
        let newer = pc.files.get(&rel).is_some_and(|(_, t)| pc_is_newer(*t, pc.clock_ahead, f.changed));
        if newer {
            out.newer_on_pc.push(rel);
        } else {
            out.send.push(rel);
        }
    }
    Ok(out)
}

/// Whether the PC needs this one file (an input named in the command).
pub fn needs_sending(client: &AgentClient, f: &LocalFile, rel: &str, clock_ahead: f64) -> Result<bool, ClientError> {
    let st = client.stat(rel)?;
    let (Some(size), Some(mtime)) = (st["size"].as_u64(), st["mtime"].as_f64()) else {
        // Not there, or a PC helper older than 0.1.8 that doesn't tell the time.
        return Ok(st["size"].as_u64() != Some(f.size));
    };
    Ok(!same_file(f.size, f.mtime, (size, mtime)) && !pc_is_newer(mtime, clock_ahead, f.changed))
}

/// Files the PC still has although they were deleted on this Mac: (PC-relative path, size, time).
///
/// A file missing here isn't proof of that: it may be a new result still on its way. So Syncthing on
/// this Mac is asked, which remembers every file it had. And a file the PC wrote after the deletion is
/// a new one.
pub fn deleted_here(
    st: &Syncthing,
    shared: &str,
    inside: &str,
    pc: &PcFiles,
    is_here: impl Fn(&str) -> bool + Sync,
) -> Vec<(String, u64, f64)> {
    let extra: Vec<(&String, &(u64, f64))> = pc.files.iter().filter(|(rel, _)| !is_here(rel)).collect();
    if extra.is_empty() || st.scan(shared, &[inside.to_string()]).is_err() {
        return vec![];
    }
    let prefix = format!("workspace/{shared}/");
    let gone = on_threads(8, &extra, |(rel, (_, mtime))| {
        rel.strip_prefix(&prefix)
            .and_then(|file| st.deleted_at(shared, file))
            .is_some_and(|at| !pc_is_newer(*mtime, pc.clock_ahead, at))
            && !is_here(rel)
    });
    extra.into_iter().zip(gone).filter(|(_, g)| *g).map(|((r, (s, t)), _)| (r.clone(), *s, *t)).collect()
}

/// Wait until these files are gone from the PC. The folder copy does that by itself, usually within
/// a second or two of being told to look; when it is busy, PC Bridge has them removed directly.
///
/// Must be done before a job starts: a deletion arriving while the job writes the same names makes
/// Syncthing put the new files aside as `*.sync-conflict-*`.
pub fn remove_on_pc(client: &AgentClient, mut files: Vec<(String, u64, f64)>) -> Result<(), ClientError> {
    let end = Instant::now() + DELETE_WAIT;
    while let Some((rel, _, _)) = files.last() {
        if client.stat(rel)?["exists"] != serde_json::Value::Bool(true) {
            files.pop();
        } else if Instant::now() >= end {
            client.remove_files(&files)?;
            break;
        } else {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_that_keeps_the_size_is_another_file() {
        assert!(same_file(10, Some(1000.1234), (10, 1000.123)));
        assert!(!same_file(10, Some(1001.0), (10, 1000.0)));
        assert!(!same_file(11, Some(1000.0), (10, 1000.0)));
        assert!(!same_file(10, None, (10, 1000.0)));
    }

    #[test]
    fn only_a_later_change_on_the_pc_counts_as_newer() {
        assert!(pc_is_newer(1000.0, 0.0, 990.0));
        assert!(!pc_is_newer(1000.0, 0.0, 1000.5));
        // The PC's clock is 20 s ahead: written at 980, before the edit here at 990.
        assert!(!pc_is_newer(1000.0, 20.0, 990.0));
        // 20 s behind: an edit here two seconds after the version the PC has is still sent.
        assert!(!pc_is_newer(1000.0, -20.0, 1002.0));
    }

    #[test]
    fn answers_keep_their_order() {
        let items: Vec<u32> = (0..100).collect();
        assert_eq!(on_threads(8, &items, |n| n * 2), items.iter().map(|n| n * 2).collect::<Vec<_>>());
    }
}
