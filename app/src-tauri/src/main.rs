// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod away;
mod mac;
mod news;
mod state;
mod tray;
mod updates;
mod util;
mod win;

use bridge_core::config::BridgeConfig;
use bridge_core::router::Target;
use bridge_core::shim::{Engine, StdIo};
use tauri::{Manager, RunEvent, WindowEvent};

/// The same binary has three jobs:
///   pc-bridge                 -> desktop app (menu bar / tray + window)
///   pc-bridge mcp             -> MCP server for Claude (stdio)
///   pc-bridge shim <tool> ... -> transparent redirect used by ~/.pcbridge/bin/<tool>
///   pc-bridge run -- <cmd...> -> "run this on the PC" from a terminal
///   pc-bridge finder <action> <files...> -> Finder Quick Actions (Encode / Upscale / Transcribe on PC)
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("mcp") => {
            let engine = Engine::from_config(BridgeConfig::load());
            if let Err(e) = bridge_core::mcp::serve_stdio(&engine) {
                eprintln!("pc-bridge mcp: {e}");
                std::process::exit(1);
            }
        }
        Some("doctor") => {
            // Plain-text health check for support: what the setup screens see, without the window.
            let report = serde_json::json!({ "tailscale": mac::tailscale_status() });
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        }
        Some("shim") if args.len() >= 3 => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
            let engine = Engine::from_config(BridgeConfig::load());
            let r = engine.run(&args[2], &args[3..], &cwd, None, &mut StdIo);
            std::process::exit(r.exit_code);
        }
        Some("run") => {
            let rest: Vec<String> = args[2..].iter().skip_while(|a| *a == "--").cloned().collect();
            let Some((tool, tail)) = rest.split_first() else {
                eprintln!("usage: pc-bridge run -- <command> [args...]");
                std::process::exit(2);
            };
            let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
            let engine = Engine::from_config(BridgeConfig::load());
            let r = engine.run(tool, tail, &cwd, Some(Target::Pc), &mut StdIo);
            eprintln!("[PC Bridge] ran on {:?} in {:.1}s — {}", r.target, r.seconds, r.reason);
            std::process::exit(r.exit_code);
        }
        Some("finder") if args.len() >= 3 => {
            std::process::exit(bridge_core::finder::run_cli(&args[2], &args[3..]));
        }
        Some("--version") => println!("pc-bridge {}", env!("CARGO_PKG_VERSION")),
        _ => run_gui(args.iter().any(|a| a == "--minimized")),
    }
}

fn run_gui(minimized: bool) {
    let app_state = state::AppState::default();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(app_state.clone())
        .setup(move |app| {
            // Mac release builds: run from /Applications so updates work (may restart from there).
            mac::heal_install_location(app.handle(), minimized);
            let memory = news::Memory::load(bridge_core::config::home_dir().join("updates.json"));
            // After an update the window is open or closed as it was before.
            let minimized = memory.take_reopen().map_or(minimized, |open| !open);
            app.manage(memory);
            app.manage(updates::Updates::default());
            tray::build(app.handle())?;
            updates::spawn_auto_update(app.handle().clone());
            if cfg!(target_os = "macos") {
                // Move a pairing key an old version left in the Keychain to ~/.pcbridge/token now,
                // while the app is open: the shim and MCP server never read the Keychain.
                std::thread::spawn(|| {
                    let _ = bridge_core::secrets::get_token();
                });
            }
            if minimized {
                if let Some(w) = app.get_webview_window("main") {
                    if cfg!(target_os = "macos") {
                        let _ = w.destroy(); // made when first opened from the menu bar
                    } else {
                        let _ = w.hide();
                    }
                }
            }
            if cfg!(windows) {
                win::after_update();
                win::spawn_watchdog(app.handle().clone(), app_state.clone());
            } else {
                // Before the threads below: they save the settings too, and one of them could undo
                // what this one remembers.
                mac::after_update();
                // Restart this Mac's private Syncthing if folders were shared before.
                let st = app_state.clone();
                std::thread::spawn(move || {
                    let mut cfg = BridgeConfig::load();
                    if !cfg.shared_folders.is_empty() && !cfg.syncthing_api_key.is_empty() {
                        // Refresh both sides' folder settings; if the PC is off, just start ours.
                        if mac::apply_sharing(&st, &mut cfg).is_err() {
                            let _ = mac::ensure_local_syncthing(&st, &mut cfg);
                        }
                    }
                    // Keep it running: if Syncthing stops (it is big work on huge folders), the
                    // copy to the PC silently stops too.
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        let mut cfg = BridgeConfig::load();
                        if !cfg.shared_folders.is_empty() && !cfg.syncthing_api_key.is_empty() {
                            let _ = mac::ensure_local_syncthing(&st, &mut cfg);
                        }
                    }
                });
                // Finder Quick Actions follow the app if it was moved or reinstalled elsewhere.
                std::thread::spawn(|| {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = bridge_core::finder::repoint(&bridge_core::finder::services_dir(), &exe);
                    }
                });
                std::thread::spawn(mac::claim_device_once);
                std::thread::spawn(mac::copy_watch_loop);
                std::thread::spawn(mac::sync_health_loop);
                // Keep Tailscale open and connected once this Mac is paired.
                std::thread::spawn(|| loop {
                    if !BridgeConfig::load().pc_host.is_empty() {
                        let _ = mac::keep_tailscale_up();
                    }
                    std::thread::sleep(std::time::Duration::from_secs(60));
                });
            }
            if minimized {
                updates::say_updated(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps PC Bridge running in the menu bar / tray. On the Mac the
            // window is really closed (its web view uses 100+ MB) and made again when reopened.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if !cfg!(target_os = "macos") {
                    let _ = window.hide();
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            mac::app_info,
            mac::get_config,
            mac::save_config,
            mac::set_redirect,
            mac::set_route,
            tray::panel_resize,
            tray::panel_hide,
            tray::open_main_at,
            tray::take_pending_tab,
            mac::tailscale_check,
            mac::pair_pc,
            mac::unpair,
            mac::share_folders,
            mac::claude_preview,
            mac::claude_install,
            mac::claude_uninstall,
            mac::network_check,
            mac::final_test,
            mac::status_snapshot,
            mac::jobs_list,
            mac::cancel_job,
            mac::add_extra_pc,
            mac::set_extra_pc_enabled,
            mac::remove_extra_pc,
            mac::pcs_overview,
            mac::schedule_job,
            mac::pc_cleanup,
            mac::wake_pc,
            mac::run_diagnostics_mac,
            mac::whats_new,
            mac::dismiss_whats_new,
            mac::stale_claude_sessions,
            mac::bad_names,
            mac::rename_bad_name,
            mac::restart_mac_sync,
            mac::restart_pc_sync,
            mac::time_saved,
            mac::finder_actions_status,
            mac::finder_actions_install,
            mac::finder_actions_remove,
            mac::job_thumbnail,
            mac::pc_models,
            mac::pc_model_pull,
            mac::pc_model_delete,
            win::win_set_idle_sleep,
            win::win_get_state,
            win::win_save_state,
            win::win_restart_helper,
            win::win_set_light_lane,
            updates::check_for_update,
            updates::update_ready,
            updates::restart_to_update,
            win::win_check_gpu,
            win::win_check_tool,
            win::win_install,
            win::win_open_tailscale,
            win::win_tailscale_check,
            win::win_claude_login,
            win::win_claude_check,
            win::win_setup_agent,
            win::win_pairing_code,
            win::win_paired_macs,
            win::win_remove_mac,
            win::win_programs,
            win::win_install_program,
            win::win_configure_wol,
            win::win_power,
            win::win_set_autostart,
            win::win_status,
            win::win_jobs,
            win::run_diagnostics_win,
        ])
        .build(tauri::generate_context!())
        .expect("error while building PC Bridge");

    app.run(|handle, event| {
        // The last window closing must not quit the app: it lives on in the menu bar.
        if let RunEvent::ExitRequested { api, code: None, .. } = &event {
            api.prevent_exit();
        }
        if let RunEvent::Exit = event {
            if let Some(s) = handle.try_state::<state::AppState>() {
                s.procs.lock().unwrap().kill_all();
            }
        }
    });
}
