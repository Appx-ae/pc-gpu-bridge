// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { invoke } from "@tauri-apps/api/core";
import type { BadName } from "./copywatch";
import type { TimeSaved } from "./timesaved";
import type { PcChip } from "./pcs";

export type Platform = "macos" | "windows" | "linux";

/** The Auto / PC / Mac switch: where heavy jobs go. */
export type Route = "auto" | "pc" | "mac";

export interface SharedFolder {
  mac_path: string;
  name: string;
}

/** A second (third…) PC. The top-level pc_* fields are the main PC. */
export interface ExtraPc {
  id: string;
  name: string;
  host: string;
  port: number;
  mac_address: string;
  root: string;
  enabled: boolean;
}

export interface BridgeConfig {
  pc_host: string;
  port: number;
  pc_root: string;
  pc_hostname: string;
  pc_mac_address: string;
  shared_folders: SharedFolder[];
  redirect_enabled: boolean;
  always_pc?: boolean;
  measured_mbps: number;
  sync_wait_secs: number;
  notify_on_fallback: boolean;
  notify_on_finish: boolean;
  seen_version: string;
  setup_complete: boolean;
  wizard_step: number;
  syncthing_api_key: string;
  /** Warn when the PC's graphics card runs too hot or out of memory during a job (default on). */
  gpu_warnings?: boolean;
  gpu_warn_temp_c?: number;
  /** Left out of the file while there are none. */
  extra_pcs?: ExtraPc[];
}

export interface WinState {
  root: string;
  wizard_step: number;
  setup_complete: boolean;
  syncthing_api_key: string;
  mac_address: string;
  want_ollama: boolean;
  want_comfy: boolean;
  want_pytorch: boolean;
  use_wsl: boolean;
  seen_version: string;
}

/** A program the PC Bridge helper can install on the PC. */
export interface PcProgram {
  key: string;
  name: string;
  why: string;
  size_gb: number;
  installed: boolean;
}

export interface ProgramsInfo {
  programs: PcProgram[];
  /** Free space on the drive programs install to, in GB (-1 when unknown). */
  free_gb: number;
  drive: string;
}

export interface InstallResult {
  ok: boolean;
  /** Installed, but Windows must restart to finish the install. */
  restart_needed?: boolean;
  exit_code: number;
  log_tail: string;
}

export interface Check {
  name: string;
  ok: boolean;
  detail: string;
  fix: string;
}

/** Error text from a failed Tauri command, always as a readable string. */
export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}

export const api = {
  appInfo: () => invoke<{ platform: Platform; version: string; binary: string }>("app_info"),
  // Mac
  getConfig: () => invoke<BridgeConfig>("get_config"),
  saveConfig: (cfg: BridgeConfig) => invoke<void>("save_config", { cfg }),
  setRedirect: (enabled: boolean) => invoke<void>("set_redirect", { enabled }),
  setRoute: (mode: Route) => invoke<void>("set_route", { mode }),
  panelResize: (height: number) => invoke<void>("panel_resize", { height }),
  panelHide: () => invoke<void>("panel_hide"),
  openMainAt: (tab: string) => invoke<void>("open_main_at", { tab }),
  takePendingTab: () => invoke<string | null>("take_pending_tab"),
  tailscaleCheck: () => invoke<any>("tailscale_check"),
  pairPc: (host: string, code: string) => invoke<{ hostname: string; root: string }>("pair_pc", { host, code }),
  unpair: () => invoke<void>("unpair"),
  shareFolders: (folders: string[]) => invoke<any>("share_folders", { folders }),
  claudePreview: () => invoke<any>("claude_preview"),
  claudeInstall: (includeClaudeMd: boolean, includeShims: boolean) =>
    invoke<string[]>("claude_install", { includeClaudeMd, includeShims }),
  claudeUninstall: () => invoke<void>("claude_uninstall"),
  networkCheck: () => invoke<any>("network_check"),
  finalTest: () => invoke<any>("final_test"),
  statusSnapshot: () => invoke<any>("status_snapshot"),
  jobsList: () => invoke<any>("jobs_list"),
  /** `pc`: the extra PC's id for its jobs; left out for the main PC. */
  cancelJob: (id: string, pc?: string | null) => invoke<void>("cancel_job", { id, pc: pc ?? null }),
  /** Run a job that hasn't started later ("tonight" = 1 am PC time, "away" = once the PC is left alone), or "now" again. */
  scheduleJob: (id: string, when: "tonight" | "away" | "now", pc?: string | null) =>
    invoke<unknown>("schedule_job", { id, when, pc: pc ?? null }),
  /** Pair one more PC with the code shown on it. */
  addExtraPc: (host: string, code: string) => invoke<{ id: string; name: string }>("add_extra_pc", { host, code }),
  setExtraPcEnabled: (id: string, enabled: boolean) => invoke<void>("set_extra_pc_enabled", { id, enabled }),
  /** Only after the user confirmed. */
  removeExtraPc: (id: string) => invoke<void>("remove_extra_pc", { id }),
  /** Every PC's chip (main first); empty with one PC. */
  pcsOverview: () => invoke<PcChip[]>("pcs_overview"),
  /** Delete PC Bridge's own old files on the PC (only after the user confirmed). */
  pcCleanup: (days: number) => invoke<{ ok: boolean; freed_bytes: number; removed: number; failed: number }>("pc_cleanup", { days }),
  wakePc: () => invoke<string>("wake_pc"),
  /** The PC's AI models; `{supported: false}` for older helpers. */
  pcModels: (refresh: boolean) => invoke<unknown>("pc_models", { refresh }),
  pcModelPull: (name: string) => invoke<unknown>("pc_model_pull", { name }),
  /** Only after the user confirmed. `name` is a model name (ollama) or exact path (comfy). */
  pcModelDelete: (kind: "ollama" | "comfy", name: string) => invoke<{ ok: boolean; freed_bytes?: number }>("pc_model_delete", { kind, name }),
  diagnosticsMac: () => invoke<Check[]>("run_diagnostics_mac"),
  whatsNew: () =>
    invoke<{ version: string; previous: string; refreshed: string[]; items: { title: string; text: string }[] } | null>("whats_new"),
  dismissWhatsNew: () => invoke<void>("dismiss_whats_new"),
  staleClaudeSessions: () => invoke<{ code: number; desktop: boolean }>("stale_claude_sessions"),
  badNames: () => invoke<BadName[]>("bad_names"),
  renameBadName: (folder: string, path: string) => invoke<string>("rename_bad_name", { folder, path }),
  restartMacSync: () => invoke<void>("restart_mac_sync"),
  restartPcSync: () => invoke<string>("restart_pc_sync"),
  timeSaved: () => invoke<TimeSaved>("time_saved"),
  finderActionsStatus: () => invoke<{ installed: boolean }>("finder_actions_status"),
  finderActionsInstall: () => invoke<string>("finder_actions_install"),
  finderActionsRemove: () => invoke<string>("finder_actions_remove"),
  /** A small preview of a job's image or video output (data URL), or null. */
  jobThumbnail: (path: string) => invoke<string | null>("job_thumbnail", { path }),
  // Windows
  winGetState: () => invoke<WinState>("win_get_state"),
  winSaveState: (state: WinState) => invoke<void>("win_save_state", { state }),
  winCheckGpu: () => invoke<any>("win_check_gpu"),
  winCheckTool: (id: string) => invoke<{ id: string; installed: boolean; detail: string }>("win_check_tool", { id }),
  winInstall: (id: string) => invoke<{ id: string; installed: boolean; detail: string }>("win_install", { id }),
  winOpenTailscale: () => invoke<void>("win_open_tailscale"),
  winTailscaleCheck: () => invoke<any>("win_tailscale_check"),
  winClaudeLogin: () => invoke<void>("win_claude_login"),
  winClaudeCheck: () => invoke<any>("win_claude_check"),
  winSetupAgent: () => invoke<any>("win_setup_agent"),
  winPairedMacs: () =>
    invoke<{ devices: { index: number; name: string; paired_at: number; device_id: string | null }[] }>("win_paired_macs"),
  winRemoveMac: (index: number) => invoke<unknown>("win_remove_mac", { index }),
  winPairingCode: (fresh: boolean) =>
    invoke<{ code: string; expires_in?: number; pc_name: string; pc_ip: string }>("win_pairing_code", { fresh }),
  winPrograms: () => invoke<ProgramsInfo>("win_programs"),
  winInstallProgram: (key: string) => invoke<InstallResult>("win_install_program", { key }),
  winConfigureWol: () => invoke<{ adapter: string; mac: string }>("win_configure_wol"),
  winPower: () => invoke<any>("win_power"),
  winSetAutostart: (enabled: boolean) => invoke<void>("win_set_autostart", { enabled }),
  checkForUpdate: () => invoke<{ available: boolean; current: string; version?: string }>("check_for_update"),
  updateReady: () => invoke<string | null>("update_ready"),
  /** False while the PC has work: the restart then follows by itself. */
  restartToUpdate: () => invoke<boolean>("restart_to_update"),
  winRestartHelper: () => invoke<{ ok: boolean; version: string }>("win_restart_helper"),
  winSetLightLane: (enabled: boolean) => invoke<{ ok: boolean; version: string }>("win_set_light_lane", { enabled }),
  winSetIdleSleep: (enabled: boolean, minutes: number) =>
    invoke<{ ok: boolean; version: string }>("win_set_idle_sleep", { enabled, minutes }),
  winStatus: () => invoke<any>("win_status"),
  winJobs: () => invoke<any[]>("win_jobs"),
  diagnosticsWin: () => invoke<Check[]>("run_diagnostics_win"),
};
