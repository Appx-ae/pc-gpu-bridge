// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Run later: words for jobs the PC is holding ("Tonight 1:00", "When you're away from the PC"),
 * and whether the "Run later" menu can be offered for a job. Pure functions, so they are tested.
 */
import type { PcJob } from "./live";

/** Held by the PC to run later (PC helper 0.1.14+). */
export function isHeld(j: PcJob): boolean {
  return j.state === "scheduled";
}

/**
 * The "Run later" menu needs a PC helper that knows about holding jobs: its job summaries carry
 * `waiting_for` (null when not held). Older helpers leave the field out, so the menu is hidden.
 */
export function canRunLater(j: PcJob): boolean {
  return (j.state === "queued" || j.state === "scheduled") && "waiting_for" in j;
}

function hm(d: Date): string {
  return `${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** "Tonight 1:00", "Today 15:30", "Tomorrow 9:00", or a date, in this Mac's time. */
export function timeWords(at: number, now: number): string {
  const d = new Date(at * 1000);
  const midnight = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((midnight(d) - midnight(new Date(now * 1000))) / 86400000);
  const h = d.getHours();
  if ((days === 0 && h >= 18) || (days === 1 && h < 6)) return `Tonight ${hm(d)}`;
  if (days === 0) return `Today ${hm(d)}`;
  if (days === 1) return `Tomorrow ${hm(d)}`;
  return `${d.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" })} ${hm(d)}`;
}

export const AWAY = "When you're away from the PC";

/** What a held job is waiting for, in words; "" for a job that isn't held. */
export function laterLabel(j: PcJob, now: number): string {
  if (!isHeld(j)) return "";
  const idle = !!j.when_idle_mins;
  if (j.waiting_for === "time" && j.scheduled_for) {
    const t = timeWords(j.scheduled_for, now);
    return idle ? `${t}, then when you're away` : t;
  }
  return idle ? AWAY : "Starting soon";
}

/** Held jobs, the soonest first (a time before "when you're away"). */
export function laterOrder(jobs: PcJob[]): PcJob[] {
  return jobs
    .filter(isHeld)
    .sort((a, b) => (a.scheduled_for ?? Infinity) - (b.scheduled_for ?? Infinity) || a.created - b.created);
}
