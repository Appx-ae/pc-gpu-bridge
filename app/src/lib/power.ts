// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * "Sleep when idle" on the PC (PC helper 0.1.14+; older helpers send no `power` in their status
 * and nothing here shows). Only real times from the PC's own sleep log, never energy estimates.
 */

export interface PcPower {
  sleep_when_idle: boolean;
  sleep_idle_mins: number;
  wol_confirmed: boolean;
  slept_secs_week: number;
  blocker: string | null;
}

export function readPower(pcStatus: any): PcPower | null {
  const p = pcStatus?.power;
  if (!p || typeof p !== "object" || typeof p.sleep_when_idle !== "boolean") return null;
  return p as PcPower;
}

/** "After 30 min with no jobs" or "Off". */
export function sleepSetting(p: PcPower): string {
  if (!p.sleep_when_idle) return "Off";
  const m = p.sleep_idle_mins;
  const when = m >= 60 && m % 60 === 0 ? `${m / 60} h` : `${m} min`;
  return `After ${when} with no jobs${p.wol_confirmed ? "" : " (waits until this Mac has woken the PC once)"}`;
}

/** "PC slept 6 h this week"; null when it hasn't slept (a minute or more). */
export function sleptLine(secs: number | null | undefined): string | null {
  if (!secs || secs < 60) return null;
  if (secs < 3600) return `PC slept ${Math.round(secs / 60)} min this week`;
  const h = secs / 3600;
  const text = h < 10 ? h.toFixed(1).replace(/\.0$/, "") : String(Math.round(h));
  return `PC slept ${text} h this week`;
}
