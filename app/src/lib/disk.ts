// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * The PC's disk space and PC Bridge's own files there (PC helper 0.1.14+; older helpers send no
 * `disk` in their status, and everything here then returns nothing to show).
 */

export interface Drive {
  path: string;
  free_bytes: number;
  total_bytes: number;
}

export interface Reclaim {
  older_than_days: number;
  jobs_count: number;
  jobs_bytes: number;
  cache_count: number;
  cache_bytes: number;
  worker_count: number;
  worker_bytes: number;
  total_bytes: number;
}

export interface PcDisk {
  root_drive: Drive | null;
  system_drive: Drive | null;
  own_bytes: number;
  reclaim: Reclaim;
}

/** The PC's disk report from its status, or null when the helper doesn't send one. */
export function readDisk(pcStatus: any): PcDisk | null {
  const d = pcStatus?.disk;
  if (!d || typeof d !== "object" || !d.reclaim || typeof d.own_bytes !== "number") return null;
  return d as PcDisk;
}

/** Sizes the way the Mac's Finder shows them (1 GB = 1000 MB): "850 MB", "2.0 GB", "312 GB", "1 TB". */
export function size(bytes: number | null | undefined): string {
  if (bytes == null || !isFinite(bytes) || bytes < 0) return "–";
  if (bytes < 1e6) return bytes < 1e3 ? `${Math.round(bytes)} bytes` : `${Math.round(bytes / 1e3)} KB`;
  if (bytes < 1e9) return `${Math.round(bytes / 1e6)} MB`;
  if (bytes < 1e10) return `${(bytes / 1e9).toFixed(1)} GB`;
  if (bytes < 999.5e9) return `${Math.round(bytes / 1e9)} GB`;
  const tb = bytes / 1e12;
  return `${Math.abs(tb - Math.round(tb)) < 0.05 ? Math.round(tb) : tb.toFixed(1)} TB`;
}

/** "D:" from "D:\\"; "" when the drive has no letter. */
export function driveName(path: string | undefined): string {
  const m = /^([A-Za-z]:)/.exec(path ?? "");
  return m ? m[1].toUpperCase() : "";
}

/** "PC drive D: 312 GB free of 1 TB" (the drive letter already ends in a colon). */
export function driveLine(d: Drive, label = "PC drive"): string {
  const name = driveName(d.path);
  return `${label}${name ? ` ${name}` : ":"} ${size(d.free_bytes)} free of ${size(d.total_bytes)}`;
}

/** Percent of the drive in use (0-100), for the thin bar. */
export function usedPct(d: Drive): number {
  return d.total_bytes > 0 ? Math.max(0, Math.min(100, (1 - d.free_bytes / d.total_bytes) * 100)) : 0;
}

export const LOW_FREE_BYTES = 10e9;
export const LOW_FREE_FRACTION = 0.05;

/** Under 10 GB or under 5% free: jobs that write big files may fail. */
export function lowSpace(d: Drive | null | undefined): boolean {
  if (!d || !(d.total_bytes > 0)) return false;
  return d.free_bytes < LOW_FREE_BYTES || d.free_bytes / d.total_bytes < LOW_FREE_FRACTION;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Exactly what "Clean up" deletes, one line per kind that has something; [] when nothing. */
export function cleanupItems(r: Reclaim): string[] {
  const days = plural(r.older_than_days, "day", "days");
  const out: string[] = [];
  if (r.jobs_count) out.push(`${plural(r.jobs_count, "finished job folder", "finished job folders")} older than ${days} (logs and copies of outputs) · ${size(r.jobs_bytes)}`);
  if (r.cache_count) out.push(`${plural(r.cache_count, "saved result", "saved results")} not reused for ${days} · ${size(r.cache_bytes)}`);
  if (r.worker_count) out.push(`${plural(r.worker_count, "scratch folder", "scratch folders")} of tasks handed to Claude on the PC, older than ${days} · ${size(r.worker_bytes)}`);
  return out;
}

/** The confirmation dialog's text. */
export function cleanupConfirmText(r: Reclaim, root: string): string {
  return [
    `This deletes PC Bridge's own files on the PC (${size(r.total_bytes)}):`,
    ...cleanupItems(r).map((l) => `• ${l}`),
    "",
    `Your shared folders, jobs still waiting or running, and anything outside ${root || "PC Bridge's folder"} are not touched. Results the Mac hasn't fetched yet are kept.`,
    "This can't be undone.",
  ].join("\n");
}

export function freedLine(bytes: number): string {
  return bytes > 0 ? `Freed ${size(bytes)}` : "Nothing needed cleaning up";
}
