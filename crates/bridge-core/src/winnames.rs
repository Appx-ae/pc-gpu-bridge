// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! File and folder names the Mac accepts but Windows refuses ("SANAZ " with a trailing space,
//! "a:b", "nul.txt"). Syncthing can't create them on the PC, so they silently never copy.
//! The scan finds them in the shared folders; renaming is only ever done when the user clicks.

use serde::Serialize;
use std::path::{Component, Path, PathBuf};

/// Stop after this many names: enough to act on, and the scan stays short on a messy folder.
pub const MAX_HITS: usize = 200;

/// Syncthing's own files, never copied.
const SYNCTHING_OWN: &[&str] = &[".stfolder", ".stignore", ".stversions"];

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BadName {
    /// Shared folder name (as in the config).
    pub folder: String,
    /// Path inside the shared folder, with `/` between parts.
    pub path: String,
    /// Why Windows refuses it, in plain words.
    pub reason: String,
    /// A name Windows accepts, for the Rename button.
    pub suggested_name: String,
}

/// Why Windows refuses `name`, in plain words, or `None` when it is fine.
pub fn problem(name: &str) -> Option<String> {
    if name.chars().any(|c| c.is_control()) {
        return Some("has a hidden control character in its name".into());
    }
    if let Some(c) = name.chars().find(|c| "<>:\"|?*".contains(*c)) {
        return Some(format!("has “{c}” in its name, which Windows doesn't allow"));
    }
    if name.ends_with(' ') {
        return Some("ends with a space".into());
    }
    if name.ends_with('.') {
        return Some("ends with a dot".into());
    }
    if let Some(r) = reserved_base(name) {
        return Some(format!("uses “{r}”, a name Windows keeps for itself"));
    }
    None
}

/// The reserved device name `name` starts with ("nul.txt" → "NUL"), if any.
fn reserved_base(name: &str) -> Option<&'static str> {
    let base = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    RESERVED.iter().copied().find(|r| r.eq_ignore_ascii_case(base))
}

/// A name Windows accepts, kept as close to the original as possible.
pub fn suggest(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    s = s.trim_end_matches([' ', '.']).to_string();
    if reserved_base(&s).is_some() {
        // "nul.txt" → "nul_.txt", "CON" → "CON_".
        let dot = s.find('.').unwrap_or(s.len());
        s.insert(dot, '_');
    }
    if s.is_empty() {
        s.push('_');
    }
    s
}

/// True when Syncthing skips `rel` (a path inside the shared folder, `/` separated) because of
/// [`crate::syncthing::IGNORES`]. Like Syncthing, a pattern not starting with `/` matches at any level.
pub fn ignored(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if SYNCTHING_OWN.contains(&name) {
        return true;
    }
    crate::syncthing::IGNORES.iter().any(|p| {
        let p = p.strip_prefix("(?d)").unwrap_or(p);
        // Try the pattern against the whole path and every tail of it that starts at a folder.
        std::iter::once(rel).chain(rel.match_indices('/').map(|(i, _)| &rel[i + 1..])).any(|tail| glob(p, tail))
    })
}

/// Syncthing-style glob: `**` matches across folders, `*` and `?` within one name.
fn glob(p: &str, s: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(b'*') if p.get(1) == Some(&b'*') => {
                let rest = p[2..].strip_prefix(b"/").unwrap_or(&p[2..]);
                (0..=s.len()).any(|i| (i == 0 || s[i - 1] == b'/') && go(rest, &s[i..])) || go(&p[2..], s)
            }
            Some(b'*') => (0..=s.len()).take_while(|&i| i == 0 || s[i - 1] != b'/').any(|i| go(&p[1..], &s[i..])),
            Some(b'?') => s.first().is_some_and(|c| *c != b'/') && go(&p[1..], &s[1..]),
            Some(c) => s.first() == Some(c) && go(&p[1..], &s[1..]),
        }
    }
    go(p.as_bytes(), s.as_bytes())
}

/// Every name Windows refuses in the shared folders (`(name, path on this Mac)`), up to `limit`.
/// Symbolic links are reported by name but never followed; ignored folders are skipped; a refused
/// folder is reported once and not opened (nothing inside it copies until it is renamed).
pub fn scan(folders: &[(String, PathBuf)], limit: usize) -> Vec<BadName> {
    let mut out = vec![];
    for (folder, root) in folders {
        let mut stack = vec![(root.clone(), String::new())];
        while let Some((dir, rel_dir)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                if out.len() >= limit {
                    return out;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let rel = if rel_dir.is_empty() { name.clone() } else { format!("{rel_dir}/{name}") };
                if ignored(&rel) {
                    continue;
                }
                if let Some(reason) = problem(&name) {
                    out.push(BadName { folder: folder.clone(), path: rel, reason, suggested_name: suggest(&name) });
                    continue;
                }
                // DirEntry::file_type does not follow symbolic links.
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push((e.path(), rel));
                }
            }
        }
    }
    out
}

/// Rename `rel` inside the shared folder `root` to its suggested name, refusing anything outside
/// the folder or a name that is already taken (nothing is ever overwritten). Returns the new path.
pub fn rename_to_suggested(root: &Path, rel: &str) -> Result<String, String> {
    let rel_path = Path::new(rel);
    if rel.is_empty() || !rel_path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err("That isn't a path inside the shared folder.".into());
    }
    let root = root.canonicalize().map_err(|_| "The shared folder isn't there any more.".to_string())?;
    let item = root.join(rel_path);
    let name = item.file_name().and_then(|n| n.to_str()).ok_or("That name can't be read.")?.to_string();
    // The folder holding it, with links resolved, must still be inside the shared folder.
    let parent = item
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .filter(|p| p.starts_with(&root))
        .ok_or("That isn't inside the shared folder.")?;
    let from = parent.join(&name);
    std::fs::symlink_metadata(&from).map_err(|_| format!("“{name}” isn't there any more."))?;
    if problem(&name).is_none() {
        return Err(format!("“{name}” is already fine for Windows."));
    }
    let new_name = suggest(&name);
    let to = parent.join(&new_name);
    if std::fs::symlink_metadata(&to).is_ok() {
        return Err(format!("Couldn't rename: “{new_name}” already exists there. Rename it yourself in Finder."));
    }
    std::fs::rename(&from, &to).map_err(|e| format!("Couldn't rename “{name}”: {e}"))?;
    Ok(match rel.rfind('/') {
        Some(i) => format!("{}/{new_name}", &rel[..i]),
        None => new_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_refuses() {
        assert_eq!(problem("SANAZ ").as_deref(), Some("ends with a space"));
        assert_eq!(problem("draft.").as_deref(), Some("ends with a dot"));
        assert!(problem("a:b").unwrap().contains("“:”"));
        for n in ["a<b", "a>b", "say \"hi\"", "a|b", "why?", "*.mov", "tab\there", "bell\u{7}"] {
            assert!(problem(n).is_some(), "{n}");
        }
        for n in ["CON", "con", "Nul.txt", "nul.tar.gz", "COM1", "lpt9.log", "aux "] {
            assert!(problem(n).is_some(), "{n}");
        }
    }

    #[test]
    fn names_windows_accepts() {
        for n in ["SANAZ", ".hidden", "My Videos", "console", "COM10", "nullable.txt", "con-artist", "café", "a.b.c"] {
            assert_eq!(problem(n), None, "{n}");
        }
    }

    #[test]
    fn suggestions_are_accepted_by_windows() {
        assert_eq!(suggest("SANAZ "), "SANAZ");
        assert_eq!(suggest("draft..."), "draft");
        assert_eq!(suggest("a:b?.mov"), "a_b_.mov");
        assert_eq!(suggest("nul.txt"), "nul_.txt");
        assert_eq!(suggest("CON"), "CON_");
        assert_eq!(suggest("aux "), "aux_");
        assert_eq!(suggest(" . "), "_");
        for n in ["SANAZ ", "x.", "a:b", "nul.txt", "CON", "aux .", "q\u{1}", "...", "com3. "] {
            assert_eq!(problem(&suggest(n)), None, "{n} → {}", suggest(n));
        }
    }

    #[test]
    fn ignores_follow_syncthing_patterns() {
        assert!(ignored("node_modules"));
        assert!(ignored("app/node_modules"));
        assert!(ignored("a/b/.git"));
        assert!(ignored(".DS_Store"));
        assert!(ignored("clip.mov.pcbridge-part"));
        assert!(ignored("ios/build"));
        assert!(ignored("apps/mobile/ios/Pods"));
        assert!(ignored("android/app/build"));
        assert!(ignored(".stversions"));
        assert!(!ignored("build"));
        assert!(!ignored("src/main.rs"));
        assert!(!ignored("node_modules_old"));
        assert!(!ignored("android/app/src"));
    }

    // Windows can't create these names at all (that's what the check is for), so this runs on Mac/Linux.
    #[cfg(unix)]
    #[test]
    fn scan_finds_bad_names_and_skips_ignored() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("SANAZ /inside")).unwrap();
        std::fs::write(r.join("SANAZ /inside/x:y.txt"), "").unwrap();
        std::fs::create_dir_all(r.join("ok/deeper")).unwrap();
        std::fs::write(r.join("ok/deeper/nul.txt"), "").unwrap();
        std::fs::write(r.join("ok/fine.txt"), "").unwrap();
        std::fs::create_dir_all(r.join("node_modules/pkg")).unwrap();
        std::fs::write(r.join("node_modules/pkg/aux.js"), "").unwrap();
        let mut hits = scan(&[("Work".into(), r.to_path_buf())], MAX_HITS);
        hits.sort_by(|a, b| a.path.cmp(&b.path));
        let paths: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(paths, ["SANAZ ", "ok/deeper/nul.txt"]);
        assert_eq!(hits[0].suggested_name, "SANAZ");
        assert_eq!(hits[0].folder, "Work");
        assert_eq!(scan(&[("Work".into(), r.to_path_buf())], 1).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn scan_does_not_follow_links() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("bad?.txt"), "").unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        assert!(scan(&[("W".into(), d.path().to_path_buf())], MAX_HITS).is_empty());
    }

    // Windows can't create these names at all (that's what the check is for), so this runs on Mac/Linux.
    #[cfg(unix)]
    #[test]
    fn rename_fixes_the_name_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("a/SANAZ ")).unwrap();
        std::fs::write(r.join("a/SANAZ /photo.jpg"), "x").unwrap();
        assert_eq!(rename_to_suggested(r, "a/SANAZ ").unwrap(), "a/SANAZ");
        assert!(r.join("a/SANAZ/photo.jpg").exists());

        std::fs::write(r.join("nul.txt"), "new").unwrap();
        std::fs::write(r.join("nul_.txt"), "keep").unwrap();
        assert!(rename_to_suggested(r, "nul.txt").unwrap_err().contains("already exists"));
        assert_eq!(std::fs::read_to_string(r.join("nul_.txt")).unwrap(), "keep");
        assert!(r.join("nul.txt").exists());

        assert!(rename_to_suggested(r, "../x ").is_err());
        assert!(rename_to_suggested(r, "/etc/x ").is_err());
        assert!(rename_to_suggested(r, "a/SANAZ").unwrap_err().contains("already fine"));
        assert!(rename_to_suggested(r, "gone ").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rename_refuses_paths_through_links_outside() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("bad "), "").unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        assert!(rename_to_suggested(d.path(), "link/bad ").is_err());
        assert!(outside.path().join("bad ").exists());
    }
}
