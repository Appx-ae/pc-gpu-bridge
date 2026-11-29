// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Where this build comes from: the license, the copyright holder and the official project.
//!
//! These values are sent with every request to the PC and are shown on the Settings page,
//! so a copy that has been renamed or resold can still be traced back to the original.

/// The license PC Bridge is released under (an SPDX identifier).
pub const LICENSE: &str = "PolyForm-Noncommercial-1.0.0";
/// The copyright holder.
pub const COPYRIGHT: &str = "Copyright (c) 2026 walidriachy";
/// The official project. Real releases only come from here.
pub const HOME: &str = "https://github.com/walidriachy/pc-gpu-bridge";
/// A build fingerprint that stays the same across versions.
pub const FINGERPRINT: &str = "pcbridge-origin-wr-1c8d4870bc08";

/// The User-Agent sent with every request to the PC.
pub fn user_agent() -> String {
    format!(
        "pc-bridge/{} (+{HOME}; {FINGERPRINT}; build {} {})",
        env!("CARGO_PKG_VERSION"),
        crate::build_stamp::BUILD_SHORT,
        crate::build_stamp::BUILD_DATE
    )
}
