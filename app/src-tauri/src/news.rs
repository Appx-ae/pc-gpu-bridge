// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! What is new in this version, read from CHANGELOG.md, and what people were told about updates
//! (kept in updates.json next to the settings).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

#[derive(Debug, Serialize, PartialEq)]
pub struct Item {
    pub title: String,
    pub text: String,
}

/// This version's entries for this system.
pub fn this_version() -> Vec<Item> {
    items(CHANGELOG, env!("CARGO_PKG_VERSION"), !cfg!(windows))
}

/// Bold, code and links as plain words.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        let link = rest[start..].find("](").and_then(|mid| {
            let end = rest[start + mid..].find(')')?;
            Some((&rest[start + 1..start + mid], start + mid + end + 1))
        });
        let Some((words, end)) = link else { break };
        out.push_str(&rest[..start]);
        out.push_str(words);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "").trim().to_string()
}

/// The entries of one version. Titles that end in (Mac) or (Windows) are only for that system.
fn items(changelog: &str, version: &str, mac: bool) -> Vec<Item> {
    let head = format!("## [{version}]");
    let mut entries: Vec<String> = vec![];
    for line in changelog.lines().skip_while(|l| !l.starts_with(&head)).skip(1).take_while(|l| !l.starts_with("## ")) {
        if let Some(entry) = line.strip_prefix("- ") {
            entries.push(entry.into());
        } else if let (Some(more), Some(last)) = (line.strip_prefix("  "), entries.last_mut()) {
            last.push(' ');
            last.push_str(more.trim());
        }
    }
    let other = if mac { "(Windows)" } else { "(Mac)" };
    entries
        .iter()
        .filter_map(|entry| {
            let (title, text) = entry.strip_prefix("**").and_then(|e| e.split_once("**")).unwrap_or(("", entry));
            let title = title.trim_end_matches(['.', ':']);
            if title.ends_with(other) {
                return None;
            }
            let title = title.trim_end_matches("(Mac)").trim_end_matches("(Windows)");
            Some(Item { title: plain(title), text: plain(text) })
        })
        .collect()
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// The last notification, so nobody is told the same thing twice.
    told: String,
    /// Set just before an update restarts the app: open the window afterwards, or stay hidden.
    reopen: Option<bool>,
}

pub struct Memory {
    file: PathBuf,
    told: Mutex<Told>,
}

impl Memory {
    pub fn load(file: PathBuf) -> Self {
        let told = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Memory { file, told: Mutex::new(told) }
    }

    fn change(&self, f: impl FnOnce(&mut Told)) {
        let mut told = self.told.lock().unwrap();
        f(&mut told);
        let _ = self.file.parent().map(std::fs::create_dir_all);
        let tmp = self.file.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_string(&*told).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.file);
        }
    }

    /// True the first time it is asked about `key`.
    pub fn tell_once(&self, key: &str) -> bool {
        if self.told.lock().unwrap().told == key {
            return false;
        }
        self.change(|t| t.told = key.into());
        true
    }

    pub fn set_reopen(&self, open: Option<bool>) {
        self.change(|t| t.reopen = open);
    }

    /// Whether the update that just restarted the app wants the window open. Answers once.
    pub fn take_reopen(&self) -> Option<bool> {
        let open = self.told.lock().unwrap().reopen;
        if open.is_some() {
            self.set_reopen(None);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "# Changelog\n\n## [Unreleased]\n\n- **Not yet.** No.\n\n## [0.2.0] - 2027-01-01\n\n### Added\n- **Run later.** A `job` can wait\n  for the night, see [the guide](https://example.com/a).\n- **Finder (Mac).** Quick Actions.\n\n### Fixed\n- **Sleep (Windows):** The PC sleeps.\n- Small [fixes].\n\n## [0.1.0]\n\n- **Old.** First.\n";

    #[test]
    fn entries_of_one_version_for_one_system() {
        let mac = items(NOTES, "0.2.0", true);
        assert_eq!(mac.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Run later", "Finder", ""]);
        assert_eq!(mac[0].text, "A job can wait for the night, see the guide.");
        assert_eq!(mac[2].text, "Small [fixes].");
        assert_eq!(items(NOTES, "0.2.0", false)[1].title, "Sleep");
        assert!(items(NOTES, "0.3.0", true).is_empty());
    }

    #[test]
    fn this_version_has_notes() {
        assert!(!this_version().is_empty());
    }

    #[test]
    fn told_once_and_reopened_once_across_restarts() {
        let file = std::env::temp_dir().join(format!("pcbridge-told-{}", std::process::id())).join("updates.json");
        let m = Memory::load(file.clone());
        assert!(m.tell_once("ready:0.2.0"));
        assert!(!m.tell_once("ready:0.2.0"));
        m.set_reopen(Some(false));
        let m = Memory::load(file.clone());
        assert!(!m.tell_once("ready:0.2.0"));
        assert!(m.tell_once("ready:0.3.0"));
        assert_eq!(m.take_reopen(), Some(false));
        assert_eq!(Memory::load(file.clone()).take_reopen(), None);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
