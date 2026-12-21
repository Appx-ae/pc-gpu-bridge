// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
fn main() {
    release_has_notes();
    tauri_build::build()
}

/// The app shows its CHANGELOG.md entry after an update, so a release can't be built without one.
fn release_has_notes() {
    const FILE: &str = "../../CHANGELOG.md";
    println!("cargo:rerun-if-changed={FILE}");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let notes = std::fs::read_to_string(FILE).unwrap_or_default();
    let found = notes.lines().any(|l| l.starts_with(&format!("## [{version}]")));
    if !found && std::env::var("PROFILE").as_deref() == Ok("release") {
        panic!("CHANGELOG.md has no entry for version {version}");
    }
}
