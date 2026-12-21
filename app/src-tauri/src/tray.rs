// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Menu bar (Mac) / system tray (Windows) icon: green = PC ready, yellow = asleep / waking,
//! red = not connected. The menu shows GPU, VRAM, Mac vs PC free RAM, the current job and quick actions.

use bridge_core::config::BridgeConfig;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Green,
    Yellow,
    Red,
}

pub struct TrayItems {
    status: MenuItem<Wry>,
    gpu: MenuItem<Wry>,
    ram: MenuItem<Wry>,
    job: MenuItem<Wry>,
    pause: Option<CheckMenuItem<Wry>>,
    menu: Menu<Wry>,
    /// "Restart to update to X.Y.Z", at the top of the menu while an update waits.
    update: MenuItem<Wry>,
    update_shown: AtomicBool,
}

/// A 32x32 filled circle with a soft edge.
pub fn dot(light: Light) -> Image<'static> {
    let (r, g, b) = match light {
        Light::Green => (34u8, 197u8, 94u8),
        Light::Yellow => (234, 179, 8),
        Light::Red => (239, 68, 68),
    };
    let n = 32usize;
    let mut px = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let d = (((x as f32 - 15.5).powi(2) + (y as f32 - 15.5).powi(2)).sqrt() - 11.0).clamp(0.0, 1.0);
            px.extend_from_slice(&[r, g, b, ((1.0 - d) * 255.0) as u8]);
        }
    }
    Image::new_owned(px, n as u32, n as u32)
}

/// Menu bar icon on the Mac: the status dot, then the GPU load of the last 12 samples as a violet
/// line (44 x 14 points in the design), drawn at 2x for Retina screens.
pub fn sparkline_icon(light: Light, samples: &[f64]) -> Image<'static> {
    let (h, dot_d, gap, line_w) = (36usize, 14usize, 10usize, 88usize);
    let w = dot_d + gap + line_w;
    let mut px = vec![0u8; w * h * 4];
    let mut put = |x: usize, y: usize, rgb: (u8, u8, u8), a: f32| {
        if x < w && y < h {
            let i = (y * w + x) * 4;
            let old = px[i + 3] as f32 / 255.0;
            let na = a.max(old);
            px[i..i + 4].copy_from_slice(&[rgb.0, rgb.1, rgb.2, (na * 255.0) as u8]);
        }
    };
    let dot_rgb = match light {
        Light::Green => (52u8, 211u8, 153u8),
        Light::Yellow => (251, 191, 36),
        Light::Red => (248, 113, 113),
    };
    let (cx, cy, r) = (dot_d as f32 / 2.0 - 0.5, h as f32 / 2.0 - 0.5, dot_d as f32 / 2.0 - 1.0);
    for y in 0..h {
        for x in 0..dot_d {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() - r;
            put(x, y, dot_rgb, (1.0 - d).clamp(0.0, 1.0));
        }
    }
    let last: Vec<f64> = samples.iter().rev().take(12).rev().copied().collect();
    if last.len() >= 2 {
        let x0 = (dot_d + gap) as f32;
        let (top, bottom) = (4.0f32, h as f32 - 4.0);
        let pts: Vec<(f32, f32)> = last
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = x0 + i as f32 * (line_w as f32 - 1.0) / (last.len() - 1) as f32;
                let y = bottom - (v.clamp(0.0, 100.0) as f32 / 100.0) * (bottom - top);
                (x, y)
            })
            .collect();
        let violet = (167u8, 139u8, 250u8);
        // Anti-aliased thick line: distance from each pixel to the nearest segment.
        for y in 0..h {
            for x in dot_d + gap..w {
                let p = (x as f32, y as f32);
                let mut best = f32::MAX;
                for s in pts.windows(2) {
                    let (a, b) = (s[0], s[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    let d = ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt();
                    best = best.min(d);
                }
                put(x, y, violet, (2.2 - best).clamp(0.0, 1.0));
            }
        }
    }
    Image::new_owned(px, w as u32, h as u32)
}

fn gb(v: &Value) -> String {
    v.as_f64().map(|b| format!("{:.1} GB", b / (1u64 << 30) as f64)).unwrap_or_else(|| "–".into())
}

pub struct Snapshot {
    pub light: Light,
    /// GPU load now (None when the PC didn't answer) and over the last minute.
    pub gpu_pct: Option<f64>,
    pub gpu_history: Vec<f64>,
    pub status: String,
    pub gpu: String,
    pub ram: String,
    pub job: String,
}

pub fn summarize(
    pc: Option<&Value>,
    gpu: Option<&Value>,
    mac_free: Option<u64>,
    light: Light,
    status: &str,
) -> Snapshot {
    let g = gpu.and_then(|g| g["gpus"].get(0));
    let gpu_line = match g {
        Some(g) => format!(
            "GPU {}% · VRAM {:.1}/{:.0} GB",
            g["utilization"].as_f64().unwrap_or(0.0),
            g["vram_used_mb"].as_f64().unwrap_or(0.0) / 1024.0,
            g["vram_total_mb"].as_f64().unwrap_or(0.0) / 1024.0
        ),
        None => "GPU: –".into(),
    };
    let pc_free = pc.map(|p| &p["memory"]["available_bytes"]).cloned().unwrap_or(Value::Null);
    let ram = match mac_free {
        Some(m) => format!("Free RAM: Mac {} · PC {}", gb(&Value::from(m)), gb(&pc_free)),
        None => format!("Free RAM (PC): {}", gb(&pc_free)),
    };
    let job = pc
        .and_then(|p| p["running"].as_array())
        .and_then(|r| r.first())
        .map(|j| format!("Running: {}", j["name"].as_str().unwrap_or("job").chars().take(40).collect::<String>()))
        .unwrap_or_else(|| {
            let waiting = pc.and_then(|p| p["waiting"].as_u64()).unwrap_or(0);
            if waiting > 0 {
                format!("{waiting} job(s) waiting")
            } else {
                "No job running".into()
            }
        });
    let gpu_pct = g.and_then(|g| g["utilization"].as_f64());
    let gpu_history: Vec<f64> = gpu
        .and_then(|g| g["history"].as_array())
        .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
        .unwrap_or_default();
    Snapshot { light, gpu_pct, gpu_history, status: status.into(), gpu: gpu_line, ram, job }
}

fn snapshot() -> Snapshot {
    if cfg!(windows) {
        let c = crate::win::local_client();
        let st = c.as_ref().and_then(|c| c.status().ok());
        let gpu = c.as_ref().and_then(|c| c.gpu().ok());
        let ts_ok = crate::mac::tailscale_status()["running"] == true;
        let (light, label) = match (st.is_some(), ts_ok) {
            (true, true) => (Light::Green, "Ready for jobs from your Mac"),
            (true, false) => (Light::Yellow, "Tailscale is off — the Mac can't reach this PC"),
            _ => (Light::Red, "PC Bridge agent isn't running"),
        };
        summarize(st.as_ref(), gpu.as_ref(), None, light, label)
    } else {
        let cfg = BridgeConfig::load();
        let mac_free = Some(bridge_core::memory::local_memory().available_bytes);
        if !cfg.is_paired() {
            return summarize(None, None, mac_free, Light::Red, "Not set up yet");
        }
        let c = bridge_core::client::AgentClient::new(cfg.base_url(), bridge_core::secrets::get_token());
        match c.status() {
            Ok(st) => {
                let _ = c.post_json("/peer/memory", &serde_json::json!(bridge_core::memory::local_memory()));
                let gpu = c.gpu().ok();
                crate::mac::observe_gpu(&cfg, Some(&st), gpu.as_ref());
                let label = if cfg.redirect_enabled { "PC ready" } else { "PC ready (redirecting paused)" };
                summarize(Some(&st), gpu.as_ref(), mac_free, Light::Green, label)
            }
            Err(bridge_core::client::ClientError::Unauthorized) => {
                summarize(None, None, mac_free, Light::Red, "PC didn't accept this Mac's key — pair again")
            }
            Err(_) => {
                crate::mac::observe_gpu(&cfg, None, None);
                summarize(None, None, mac_free, Light::Yellow, "PC asleep or offline — will wake for jobs")
            }
        }
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let disabled = |id: &str, text: &str| MenuItem::with_id(app, id, text, false, None::<&str>);
    let status = disabled("status", "Checking…")?;
    let gpu = disabled("gpu", "GPU: –")?;
    let ram = disabled("ram", "Free RAM: –")?;
    let job = disabled("job", "No job running")?;
    let update = MenuItem::with_id(app, "update", "", true, None::<&str>)?;
    let open_jobs = MenuItem::with_id(app, "open_jobs", "Open job folder", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open PC Bridge", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PC Bridge", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let pause = if cfg!(windows) {
        None
    } else {
        Some(CheckMenuItem::with_id(
            app,
            "pause",
            "Pause redirecting",
            true,
            !BridgeConfig::load().redirect_enabled,
            None::<&str>,
        )?)
    };
    let menu = Menu::new(app)?;
    for item in [&status as &dyn tauri::menu::IsMenuItem<Wry>, &gpu, &ram, &job, &sep1, &open_jobs] {
        menu.append(item)?;
    }
    if let Some(p) = &pause {
        menu.append(p)?;
    }
    for item in [&sep2 as &dyn tauri::menu::IsMenuItem<Wry>, &open, &quit] {
        menu.append(item)?;
    }

    TrayIconBuilder::with_id("main")
        .icon(if cfg!(target_os = "macos") { sparkline_icon(Light::Red, &[]) } else { dot(Light::Red) })
        .icon_as_template(false)
        .tooltip("PC Bridge")
        .menu(&menu)
        // Mac: a click opens the glass panel, a right-click (or Control-click) the plain menu.
        .show_menu_on_left_click(!cfg!(target_os = "macos"))
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click {
                rect,
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                if cfg!(target_os = "macos") {
                    toggle_panel(tray.app_handle(), rect);
                }
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "update" => crate::updates::restart_from_tray(app),
            "quit" => app.exit(0),
            "pause" => {
                let mut cfg = BridgeConfig::load();
                cfg.redirect_enabled = !cfg.redirect_enabled;
                let _ = cfg.save();
                refresh_pause_item(app, cfg.redirect_enabled);
            }
            "open_jobs" => open_job_folder(app),
            _ => {}
        })
        .build(app)?;

    app.manage(TrayItems { status, gpu, ram, job, pause, menu, update, update_shown: AtomicBool::new(false) });
    let handle = app.clone();
    std::thread::spawn(move || loop {
        let s = snapshot();
        if let Some(items) = handle.try_state::<TrayItems>() {
            let _ = items.status.set_text(&s.status);
            let _ = items.gpu.set_text(&s.gpu);
            let _ = items.ram.set_text(&s.ram);
            let _ = items.job.set_text(&s.job);
        }
        if let Some(tray) = handle.tray_by_id("main") {
            if cfg!(target_os = "macos") {
                let _ = tray.set_icon(Some(sparkline_icon(s.light, &s.gpu_history)));
                let _ = tray.set_title(s.gpu_pct.map(|p| format!("{p:.0}%")));
            } else {
                let _ = tray.set_icon(Some(dot(s.light)));
            }
            let _ = tray.set_tooltip(Some(format!("PC Bridge — {}", s.status)));
        }
        // Mac: often enough for the menu bar graph (the PC samples its GPU every second).
        std::thread::sleep(Duration::from_secs(if cfg!(target_os = "macos") { 5 } else { 10 }));
    });
    Ok(())
}

// ---------------------------------------------------------------- Menu bar panel (Mac)

/// Width of the glass panel in points, plus room around it for its shadow.
const PANEL_W: f64 = 384.0;
/// No transparent margin: the window is exactly the card, so the Mac's own blur and shadow fit it.
const PANEL_MARGIN: f64 = 0.0;
/// Corner radius of the panel card (--pb-r-popover), used for the native blur too.
const PANEL_RADIUS: f64 = 26.0;

/// Open the panel under the menu bar icon, or close it when it is already open.
pub fn toggle_panel(app: &AppHandle, icon: tauri::Rect) {
    if let Some(w) = app.get_webview_window("panel") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
        place_panel(&w, icon);
        let _ = w.show();
        let _ = w.set_focus();
        let _ = w.emit("panel-opened", ());
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, "panel", tauri::WebviewUrl::App("panel.html".into()))
        .title("PC Bridge")
        .inner_size(PANEL_W + PANEL_MARGIN * 2.0, 640.0)
        .decorations(false)
        .transparent(true)
        // The Mac's own frosted blur behind the card, rounded like it (the main window has the same).
        .effects(
            tauri::window::EffectsBuilder::new()
                .effect(tauri::window::Effect::HudWindow)
                .state(tauri::window::EffectState::Active)
                .radius(PANEL_RADIUS)
                .build(),
        )
        .shadow(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(true)
        .build();
    if let Ok(w) = built {
        place_panel(&w, icon);
        let _ = w.show();
        let _ = w.set_focus();
        let hide = w.clone();
        w.on_window_event(move |e| {
            if let tauri::WindowEvent::Focused(false) = e {
                let _ = hide.hide();
            }
        });
    }
}

/// Top right corner of the panel under the icon: 8 points below the menu bar, kept on screen.
fn place_panel(w: &tauri::WebviewWindow, icon: tauri::Rect) {
    let scale = w.scale_factor().unwrap_or(2.0);
    let pos = icon.position.to_logical::<f64>(scale);
    let size = icon.size.to_logical::<f64>(scale);
    let total_w = PANEL_W + PANEL_MARGIN * 2.0;
    let mut x = pos.x + size.width / 2.0 - total_w / 2.0;
    if let Ok(Some(m)) = w.current_monitor() {
        let mpos = m.position().to_logical::<f64>(scale);
        let msize = m.size().to_logical::<f64>(scale);
        // 14 points from the right edge of the screen, like the design.
        x = x.min(mpos.x + msize.width - 14.0 - PANEL_W - PANEL_MARGIN).max(mpos.x);
    }
    let y = pos.y + size.height + 8.0 - PANEL_MARGIN;
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
}

#[tauri::command]
pub fn panel_resize(height: f64, window: tauri::WebviewWindow) {
    let _ = window.set_size(tauri::LogicalSize::new(PANEL_W + PANEL_MARGIN * 2.0, height + PANEL_MARGIN * 2.0));
}

#[tauri::command]
pub fn panel_hide(window: tauri::WebviewWindow) {
    let _ = window.hide();
}

/// The page the main window should show next (set by the panel's Jobs and Settings buttons).
static PENDING_TAB: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[tauri::command]
pub fn open_main_at(tab: String, app: AppHandle) {
    *PENDING_TAB.lock().unwrap() = Some(tab.clone());
    if let Some(p) = app.get_webview_window("panel") {
        let _ = p.hide();
    }
    show_main(&app);
    let _ = app.emit_to("main", "open-tab", tab);
}

#[tauri::command]
pub fn take_pending_tab() -> Option<String> {
    PENDING_TAB.lock().unwrap().take()
}

pub fn refresh_pause_item(app: &AppHandle, redirect_enabled: bool) {
    if let Some(items) = app.try_state::<TrayItems>() {
        if let Some(p) = &items.pause {
            let _ = p.set_checked(!redirect_enabled);
        }
    }
}

/// Put the update line in the menu, or take it out when nothing waits.
pub fn show_update(app: &AppHandle, version: Option<String>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(items) = handle.try_state::<TrayItems>() else { return };
        if let Some(v) = &version {
            let _ = items.update.set_text(format!("Restart to update to {v}"));
        }
        let was = items.update_shown.swap(version.is_some(), Ordering::Relaxed);
        let _ = match (was, version.is_some()) {
            (false, true) => items.menu.insert(&items.update, 0),
            (true, false) => items.menu.remove(&items.update),
            _ => Ok(()),
        };
    });
}

pub fn show_main(app: &AppHandle) {
    let w = app.get_webview_window("main").or_else(|| {
        // Closed earlier (the Mac frees the window's memory): make it again from tauri.conf.json.
        let conf = app.config().app.windows.iter().find(|w| w.label == "main")?.clone();
        tauri::WebviewWindowBuilder::from_config(app, &conf).ok()?.build().ok()
    });
    if let Some(w) = w {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn open_job_folder(app: &AppHandle) {
    use tauri_plugin_opener::OpenerExt;
    let path = if cfg!(windows) {
        std::path::PathBuf::from(crate::win::load_state().root).join("jobs")
    } else {
        let cfg = BridgeConfig::load();
        let mapper = bridge_core::paths::PathMapper::new(cfg.shared_folders.clone(), cfg.pc_root.clone());
        let c = bridge_core::client::AgentClient::new(cfg.base_url(), bridge_core::secrets::get_token());
        c.jobs()
            .ok()
            .and_then(|j| j.as_array().cloned())
            .and_then(|jobs| {
                jobs.iter().find_map(|j| j["outputs"].as_array()?.first()?.as_str().and_then(|o| mapper.rel_to_mac(o)))
            })
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .or_else(|| cfg.shared_folders.first().map(|f| f.mac_path.clone().into()))
            .unwrap_or_else(bridge_core::config::home_dir)
    };
    let _ = app.opener().open_path(path.display().to_string(), None::<&str>);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summary_lines() {
        let pc =
            json!({"memory": {"available_bytes": 27u64 << 30}, "running": [{"name": "ffmpeg encode"}], "waiting": 0});
        let gpu = json!({"gpus": [{"utilization": 87.0, "vram_used_mb": 4096.0, "vram_total_mb": 24576.0}]});
        let s = summarize(Some(&pc), Some(&gpu), Some(6u64 << 30), Light::Green, "PC ready");
        assert_eq!(s.gpu, "GPU 87% · VRAM 4.0/24 GB");
        assert_eq!(s.ram, "Free RAM: Mac 6.0 GB · PC 27.0 GB");
        assert_eq!(s.job, "Running: ffmpeg encode");
        let idle = summarize(None, None, None, Light::Red, "x");
        assert_eq!(idle.job, "No job running");
        assert_eq!(dot(Light::Green).rgba().len(), 32 * 32 * 4);
    }
}
