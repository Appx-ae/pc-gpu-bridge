// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Notices when the copy of a shared folder to the PC stops moving: Syncthing keeps reporting
//! "99%, 12 files to go" forever when the PC can't take some files, and says nothing else.
//! Kept in memory only; a fresh app start watches again from zero.

use std::collections::HashMap;

/// No progress for this long while files are still waiting counts as stuck.
pub const STUCK_AFTER_S: u64 = 10 * 60;

#[derive(Debug, Clone, PartialEq)]
struct Track {
    need_bytes: u64,
    need_files: u64,
    /// Last time the amount left went down (or watching started), seconds since 1970.
    last_progress: u64,
}

#[derive(Debug, Default)]
pub struct Tracker {
    folders: HashMap<String, Track>,
}

impl Tracker {
    /// Record what a folder still needs at `now` (seconds since 1970). Returns `Some(since)` when
    /// it has made no progress since `since` for at least [`STUCK_AFTER_S`].
    pub fn observe(&mut self, folder: &str, need_bytes: u64, need_files: u64, now: u64) -> Option<u64> {
        // Same rule as the "Copying" notice: only count a folder that still has data to send.
        if need_bytes == 0 || need_files == 0 {
            self.folders.remove(folder);
            return None;
        }
        let t = self.folders.entry(folder.to_string()).or_insert(Track { need_bytes, need_files, last_progress: now });
        // Less left than at the last look is progress. More left (new files on the Mac) is not,
        // so a folder that keeps growing while nothing reaches the PC still shows as stuck.
        if need_bytes < t.need_bytes || need_files < t.need_files {
            t.last_progress = now;
        }
        t.need_bytes = need_bytes;
        t.need_files = need_files;
        (now.saturating_sub(t.last_progress) >= STUCK_AFTER_S).then_some(t.last_progress)
    }

    /// Stuck since when, without recording anything new.
    pub fn stuck_since(&self, folder: &str, now: u64) -> Option<u64> {
        let t = self.folders.get(folder)?;
        (now.saturating_sub(t.last_progress) >= STUCK_AFTER_S).then_some(t.last_progress)
    }

    /// Forget folders that are no longer shared.
    pub fn retain(&mut self, names: &[&str]) {
        self.folders.retain(|k, _| names.contains(&k.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressing_copy_is_not_stuck() {
        let mut t = Tracker::default();
        for i in 0..30u64 {
            // Two minutes apart, a little less left each time.
            assert_eq!(t.observe("V", 1000 - i, 50, i * 120), None);
        }
    }

    #[test]
    fn no_progress_for_ten_minutes_is_stuck() {
        let mut t = Tracker::default();
        assert_eq!(t.observe("V", 500, 3, 1000), None);
        assert_eq!(t.observe("V", 500, 3, 1000 + STUCK_AFTER_S - 1), None);
        assert_eq!(t.observe("V", 500, 3, 1000 + STUCK_AFTER_S), Some(1000));
        assert_eq!(t.stuck_since("V", 1000 + STUCK_AFTER_S), Some(1000));
        // It moves again: no longer stuck.
        assert_eq!(t.observe("V", 400, 3, 1000 + STUCK_AFTER_S + 5), None);
        assert_eq!(t.stuck_since("V", 1000 + STUCK_AFTER_S + 5), None);
    }

    #[test]
    fn growing_without_reaching_the_pc_is_still_stuck() {
        let mut t = Tracker::default();
        t.observe("V", 500, 3, 0);
        t.observe("V", 900, 5, 300);
        assert_eq!(t.observe("V", 900, 5, STUCK_AFTER_S), Some(0));
    }

    #[test]
    fn finished_or_empty_folders_reset() {
        let mut t = Tracker::default();
        t.observe("V", 500, 3, 0);
        assert_eq!(t.observe("V", 0, 0, STUCK_AFTER_S), None);
        // Starts again from zero after finishing.
        assert_eq!(t.observe("V", 500, 3, STUCK_AFTER_S + 1), None);
        // Only deletions or folders left (no bytes): not counted, like the Copying notice.
        assert_eq!(t.observe("W", 0, 7, 0), None);
        assert_eq!(t.observe("W", 0, 7, 10 * STUCK_AFTER_S), None);
    }

    #[test]
    fn folders_are_tracked_apart_and_forgotten() {
        let mut t = Tracker::default();
        t.observe("A", 10, 1, 0);
        t.observe("B", 10, 1, 0);
        t.observe("B", 5, 1, STUCK_AFTER_S - 10);
        assert_eq!(t.observe("A", 10, 1, STUCK_AFTER_S), Some(0));
        assert_eq!(t.observe("B", 5, 1, STUCK_AFTER_S), None);
        t.retain(&["B"]);
        assert_eq!(t.stuck_since("A", STUCK_AFTER_S), None);
    }
}
