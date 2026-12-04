// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Small previews of finished jobs' images and videos for the Jobs page, made with macOS's own
//! Quick Look (`qlmanage`), cached on disk by path + modified time + size, and capped in size.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Longest side of a preview, in pixels.
pub const SIZE: u32 = 240;
/// The cache never grows past this; the least recently used previews go first.
pub const CACHE_CAP_BYTES: u64 = 200 * 1024 * 1024;

/// One preview at a time: a page of rows must not start a dozen Quick Look processes at once.
static MAKING: Mutex<()> = Mutex::new(());

/// The app's cache folder for previews.
pub fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("com.pcbridge.app").join("thumbnails")
}

/// Cache file name for a file: changes when the file is replaced (new mtime or size).
pub fn cache_key(path: &Path, mtime_ns: u128, size: u64) -> String {
    // FNV-1a, twice with different seeds: stable across runs (std's hasher is not) and no new crate.
    let fnv = |seed: u64| {
        let mut h = seed;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01B3);
            }
        };
        eat(path.as_os_str().as_encoded_bytes());
        eat(&[0]);
        eat(&mtime_ns.to_le_bytes());
        eat(&size.to_le_bytes());
        h
    };
    format!("{:016x}{:016x}.png", fnv(0xcbf2_9ce4_8422_2325), fnv(0x84222325_cbf29ce4))
}

/// Which cached files to delete so the rest fit in `cap`: least recently used first.
/// Entries are (name, bytes, last used).
pub fn to_evict(mut entries: Vec<(String, u64, SystemTime)>, cap: u64) -> Vec<String> {
    let mut total: u64 = entries.iter().map(|e| e.1).sum();
    entries.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    let mut out = vec![];
    for (name, bytes, _) in entries {
        if total <= cap {
            break;
        }
        total -= bytes;
        out.push(name);
    }
    out
}

fn evict(dir: &Path, cap: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let entries: Vec<(String, u64, SystemTime)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let used = m.modified().ok().filter(|_| m.is_file())?;
            Some((e.file_name().to_string_lossy().to_string(), m.len(), used))
        })
        .collect();
    for name in to_evict(entries, cap) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Standard base64 (no new crate for a few KB).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Run Quick Look's thumbnailer into `out_dir`, giving up after `timeout`.
fn quicklook(file: &Path, out_dir: &Path, timeout: Duration) -> Option<PathBuf> {
    let mut child = std::process::Command::new("/usr/bin/qlmanage")
        .arg("-t")
        .arg("-s")
        .arg(SIZE.to_string())
        .arg("-o")
        .arg(out_dir)
        .arg(file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // qlmanage writes "<file name>.png".
    let made = out_dir.join(format!("{}.png", file.file_name()?.to_string_lossy()));
    made.is_file().then_some(made)
}

/// A `data:image/png;base64,…` preview of an image or video, or `None` (missing file, other
/// kind, Quick Look couldn't make one). Blocks while Quick Look runs: call it off the UI thread.
pub fn thumbnail(file: &Path, dir: &Path) -> Option<String> {
    // Quick Look reads HEIC too, though the Finder actions can't send it.
    let heic = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("heic"));
    if !heic && crate::finder::media_kind(file).is_none_or(|k| k == crate::finder::MediaKind::Audio) {
        return None;
    }
    let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    let mtime = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos();
    let cached = dir.join(cache_key(file, mtime, meta.len()));
    let read = |p: &Path| std::fs::read(p).ok().map(|b| format!("data:image/png;base64,{}", base64(&b)));
    if cached.is_file() {
        // Mark it used, so eviction keeps the previews people still look at.
        if let Ok(f) = std::fs::File::options().append(true).open(&cached) {
            let _ = f.set_modified(SystemTime::now());
        }
        return read(&cached);
    }
    let _one_at_a_time = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if cached.is_file() {
        return read(&cached); // made while this call waited
    }
    std::fs::create_dir_all(dir).ok()?;
    let tmp = dir.join(format!(".tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).ok()?;
    let made = quicklook(file, &tmp, Duration::from_secs(20));
    let ok = made.is_some_and(|m| std::fs::rename(m, &cached).is_ok());
    let _ = std::fs::remove_dir_all(&tmp);
    if !ok {
        return None;
    }
    evict(dir, CACHE_CAP_BYTES);
    read(&cached)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_changes_with_path_mtime_and_size_only() {
        let p = Path::new("/v/a.mp4");
        let k = cache_key(p, 1, 10);
        assert_eq!(k, cache_key(p, 1, 10));
        assert!(k.ends_with(".png") && k.len() == 36);
        assert_ne!(k, cache_key(p, 2, 10));
        assert_ne!(k, cache_key(p, 1, 11));
        assert_ne!(k, cache_key(Path::new("/v/b.mp4"), 1, 10));
    }

    #[test]
    fn eviction_drops_least_recently_used_until_under_cap() {
        let t = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        let e = vec![("new".to_string(), 50, t(30)), ("old".to_string(), 50, t(10)), ("mid".to_string(), 50, t(20))];
        assert_eq!(to_evict(e.clone(), 150), Vec::<String>::new());
        assert_eq!(to_evict(e.clone(), 100), vec!["old"]);
        assert_eq!(to_evict(e.clone(), 60), vec!["old", "mid"]);
        assert_eq!(to_evict(e, 0), vec!["old", "mid", "new"]);
    }

    #[test]
    fn eviction_on_disk_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        for (i, name) in ["a.png", "b.png", "c.png"].iter().enumerate() {
            let p = dir.path().join(name);
            std::fs::write(&p, vec![0u8; 100]).unwrap();
            let f = std::fs::File::options().append(true).open(&p).unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + i as u64)).unwrap();
        }
        evict(dir.path(), 150);
        assert!(!dir.path().join("a.png").exists() && !dir.path().join("b.png").exists());
        assert!(dir.path().join("c.png").exists());
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn no_preview_for_missing_or_other_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(thumbnail(Path::new("/nope/gone.mp4"), dir.path()).is_none());
        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, "hi").unwrap();
        assert!(thumbnail(&txt, dir.path()).is_none());
    }

    /// The real Quick Look path: a preview is made, cached under its key, and reused.
    #[cfg(target_os = "macos")]
    #[test]
    fn quicklook_makes_and_caches_a_preview() {
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31,
            21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 100, 248, 207, 80, 15, 0, 3, 134, 1, 128, 90, 52,
            125, 107, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("a b.png");
        std::fs::write(&img, PNG).unwrap();
        let cache = dir.path().join("cache");
        let url = thumbnail(&img, &cache).expect("Quick Look made no preview");
        assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));
        let files: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(files.len(), 1, "only the cached preview stays: {files:?}");
        assert_eq!(thumbnail(&img, &cache), Some(url));
    }
}
