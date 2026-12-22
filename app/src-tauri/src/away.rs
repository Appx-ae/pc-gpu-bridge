// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Is anyone at this computer? An update restarts an open window only when nobody is.

/// This long without keyboard or mouse counts as away.
const AWAY_SECS: f64 = 10.0 * 60.0;

/// Nobody has touched the computer for a while and nothing fills the screen, like a film or a
/// game played with a controller. When that can't be told, someone may be there.
pub fn nobody_here() -> bool {
    is_away(idle_secs(), watching)
}

fn is_away(idle: Option<f64>, watching: impl FnOnce() -> bool) -> bool {
    idle.is_some_and(|secs| secs >= AWAY_SECS) && !watching()
}

/// Seconds since the last keyboard or mouse input.
#[cfg(windows)]
fn idle_secs() -> Option<f64> {
    #[repr(C)]
    struct LastInputInfo {
        size: u32,
        time: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(info: *mut LastInputInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut info = LastInputInfo { size: std::mem::size_of::<LastInputInfo>() as u32, time: 0 };
    // SAFETY: `info` is valid for the call and its size is set, as Windows asks.
    let (ok, now) = unsafe { (GetLastInputInfo(&mut info), GetTickCount()) };
    // Both count milliseconds in 32 bits and start again from 0 every 49.7 days.
    (ok != 0).then(|| f64::from(now.wrapping_sub(info.time)) / 1000.0)
}

/// Windows says when a full-screen app, game or presentation shouldn't be disturbed.
#[cfg(windows)]
fn watching() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn SHQueryUserNotificationState(state: *mut i32) -> i32;
    }
    const FULL_SCREEN: std::ops::RangeInclusive<i32> = 2..=4; // busy, full-screen game, presentation
    let mut state = 0;
    // SAFETY: `state` is valid for the call.
    let result = unsafe { SHQueryUserNotificationState(&mut state) };
    result != 0 || FULL_SCREEN.contains(&state)
}

#[cfg(target_os = "macos")]
fn idle_secs() -> Option<f64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
    }
    const THIS_LOGIN: i32 = 0; // kCGEventSourceStateCombinedSessionState
    const ANY_INPUT: u32 = u32::MAX; // kCGAnyInputEventType
                                     // SAFETY: takes and returns plain numbers.
    let secs = unsafe { CGEventSourceSecondsSinceLastEventType(THIS_LOGIN, ANY_INPUT) };
    (secs >= 0.0).then_some(secs)
}

/// Films, calls and presentations keep the Mac's screen on.
#[cfg(target_os = "macos")]
fn watching() -> bool {
    let o = crate::util::run("/usr/bin/pmset", &["-g", "assertions"]);
    !o.ok() || keeps_screen_on(&o.stdout)
}

#[cfg(any(target_os = "macos", test))]
fn keeps_screen_on(assertions: &str) -> bool {
    assertions.lines().any(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some("PreventUserIdleDisplaySleep") && words.next().is_some_and(|n| n != "0")
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn idle_secs() -> Option<f64> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn watching() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn away_only_after_a_while_and_with_nothing_playing() {
        assert!(is_away(Some(AWAY_SECS), || false));
        assert!(!is_away(Some(AWAY_SECS - 1.0), || false));
        assert!(!is_away(Some(AWAY_SECS), || true));
        assert!(!is_away(None, || false));
    }

    #[test]
    fn a_film_keeps_the_screen_on() {
        let pmset = |n| {
            format!("Assertion status system-wide:\n   UserIsActive                   1\n   PreventUserIdleDisplaySleep    {n}\n")
        };
        assert!(keeps_screen_on(&pmset(1)));
        assert!(!keeps_screen_on(&pmset(0)));
        assert!(!keeps_screen_on(""));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn this_computer_can_tell() {
        assert!(idle_secs().is_some_and(|s| s >= 0.0));
        let _ = watching();
    }
}
