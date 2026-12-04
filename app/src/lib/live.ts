// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Turns the PC's real job list into what the v2 screens show: the Queued / Running / Done lanes,
 * the "Just happened" feed, counts and plain-English times. Pure functions, so they are tested.
 */
import { jobLabel } from "./format";
import { laterOrder } from "./later";

export interface PcJob {
  id: string;
  kind?: string;
  name: string;
  state: string;
  exit_code?: number | null;
  created: number;
  queued?: number | null;
  started?: number | null;
  finished?: number | null;
  duration?: number | null;
  queue_secs?: number | null;
  outputs?: string[];
  mac_outputs?: string[];
  folder?: string;
  cached?: boolean;
  reason?: string | null;
  /** "gpu", "light" (a quick check beside the GPU job) or "install". Older PC helpers leave it out. */
  lane?: string;
  /** When the running job last printed anything, and seconds since then (PC helper 0.1.14+). */
  last_output?: number | null;
  quiet_secs?: number | null;
  /** Run later (PC helper 0.1.14+): held until this Unix time, and/or until the PC is left alone. */
  scheduled_for?: number | null;
  when_idle_mins?: number | null;
  waiting_for?: "time" | "idle" | null;
  /** With several PCs: which PC has it (pc_id is set for extra PCs only). */
  pc_id?: string | null;
  pc_name?: string | null;
}

export interface HistoryRow {
  ts: number;
  tool: string;
  target: "pc" | "mac" | string;
  name?: string | null;
  seconds: number;
  pc_job_id?: string | null;
  reason?: string | null;
  /** Which PC ran it, recorded only while several PCs were paired. */
  pc_name?: string | null;
}

export const COLORS = { violet: "#a78bfa", cyan: "#38bdf8", green: "#34d399", amber: "#fbbf24", red: "#f87171", grey: "#9ca3af" };

/** 72 -> "1:12" */
export function mmss(secs: number | null | undefined): string {
  if (secs == null || !isFinite(secs)) return "–";
  const v = Math.max(0, Math.round(secs));
  const h = Math.floor(v / 3600);
  const m = Math.floor((v % 3600) / 60);
  const s = String(v % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

/** "just now", "36 s ago", "2 min ago", "3 h ago", "2 days ago". */
export function ago(unixSecs: number | null | undefined, now: number): string {
  if (!unixSecs) return "";
  const d = Math.max(0, Math.round(now - unixSecs));
  if (d < 5) return "just now";
  if (d < 60) return `${d} s ago`;
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  if (d < 86400) return `${Math.floor(d / 3600)} h ago`;
  const days = Math.floor(d / 86400);
  return days === 1 ? "1 day ago" : `${days} days ago`;
}

/** Short time for the Jobs table: "now", "4 min", "1 h", "2 d". */
export function shortAgo(unixSecs: number | null | undefined, now: number): string {
  if (!unixSecs) return "";
  const d = Math.max(0, now - unixSecs);
  if (d < 60) return "now";
  if (d < 3600) return `${Math.floor(d / 60)} min`;
  if (d < 86400) return `${Math.floor(d / 3600)} h`;
  return `${Math.floor(d / 86400)} d`;
}

/** Midnight today, local time, in Unix seconds. */
export function startOfToday(now: number): number {
  const d = new Date(now * 1000);
  d.setHours(0, 0, 0, 0);
  return d.getTime() / 1000;
}

export const FINISHED = new Set(["done", "failed", "cancelled", "interrupted"]);

export interface Lanes {
  /** Held by the PC to run later, soonest first (shown at the top of the Queued lane). */
  later: PcJob[];
  queued: PcJob[];
  running: PcJob[];
  done: PcJob[];
  doneToday: number;
}

/** A running job that has printed nothing for this long gets a calm "may be stuck" hint. */
export const QUIET_HINT_SECS = 5 * 60;

/**
 * Whole minutes a running job has been quiet, once that is QUIET_HINT_SECS or more; else null.
 * Uses the PC's own count (no clock difference between the computers). Null when the PC helper
 * doesn't send it: older helpers, and ComfyUI jobs, whose progress the PC can't see.
 */
export function quietMinutes(job: PcJob): number | null {
  const q = job.quiet_secs;
  if (job.state !== "running" || typeof q !== "number" || !isFinite(q) || q < QUIET_HINT_SECS) return null;
  return Math.floor(q / 60);
}

/** "No output for 7 min — it may be stuck", or null. Nothing is stopped automatically. */
export function quietHint(job: PcJob): string | null {
  const m = quietMinutes(job);
  return m == null ? null : `No output for ${m} min — it may be stuck`;
}

/**
 * The line above the lanes: "1 of 1 slot · Jobs run one at a time · 2 waiting · 5 done today".
 * Quick jobs in the light lane don't use a GPU slot; while one runs the line says so.
 */
export function laneSummary(running: PcJob[], slots: number, waiting: number, doneToday: number): string {
  const light = running.filter((j) => j.lane === "light").length;
  const main = running.length - light;
  return [
    `${main} of ${slots} slot${slots === 1 ? "" : "s"}`,
    light ? `${light} quick job${light === 1 ? "" : "s"} running alongside` : slots === 1 ? "Jobs run one at a time" : null,
    waiting ? `${waiting} waiting` : null,
    `${doneToday} done today`,
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Oldest waiting job first (that is the queue order); newest finished first; done = today only. */
export function lanes(jobs: PcJob[], now: number, doneShown = 5): Lanes {
  const today = startOfToday(now);
  const queued = jobs.filter((j) => j.state === "queued").sort((a, b) => (a.queued ?? a.created) - (b.queued ?? b.created));
  const running = jobs.filter((j) => j.state === "running").sort((a, b) => (a.started ?? a.created) - (b.started ?? b.created));
  const finishedToday = jobs
    .filter((j) => FINISHED.has(j.state) && (j.finished ?? j.created) >= today)
    .sort((a, b) => (b.finished ?? b.created) - (a.finished ?? a.created));
  return {
    later: laterOrder(jobs),
    queued,
    running,
    done: finishedToday.slice(0, doneShown),
    doneToday: finishedToday.filter((j) => j.state === "done").length,
  };
}

/** The reason a job went to the PC: sent with the job, else learned from the Mac's history. */
export function reasonFor(job: PcJob, history: HistoryRow[]): string {
  if (job.reason) return job.reason;
  return history.find((h) => h.pc_job_id && h.pc_job_id === job.id)?.reason || "";
}

export interface FeedEvent {
  key: string;
  t: number;
  name: string;
  what: string;
  color: string;
  /** Finished or failed: worth announcing to a screen reader. */
  announce: boolean;
}

/** What happened, newest first, from each job's own timestamps. */
export function feed(jobs: PcJob[], limit = 4): FeedEvent[] {
  const out: FeedEvent[] = [];
  for (const j of jobs) {
    const name = jobLabel(j.name);
    const what = j.state === "scheduled" ? "is waiting to run later" : "joined the queue";
    out.push({ key: `${j.id}:q`, t: j.queued ?? j.created, name, what, color: COLORS.violet, announce: false });
    if (j.started) out.push({ key: `${j.id}:s`, t: j.started, name, what: "started on the PC", color: COLORS.cyan, announce: false });
    if (j.finished && FINISHED.has(j.state)) {
      const took = j.duration ?? (j.started ? j.finished - j.started : null);
      const ev =
        j.state === "done"
          ? { what: j.cached ? "was reused from an earlier run" : `finished in ${mmss(took)} and went back to the Mac`, color: COLORS.green }
          : j.state === "failed"
            ? { what: `failed${j.exit_code ? ` (code ${j.exit_code})` : ""}`, color: COLORS.red }
            : j.state === "cancelled"
              ? { what: "was cancelled", color: COLORS.grey }
              : { what: "stopped when PC Bridge restarted", color: COLORS.grey };
      out.push({ key: `${j.id}:f`, t: j.finished, name, ...ev, announce: j.state === "done" || j.state === "failed" });
    }
  }
  return out.sort((a, b) => b.t - a.t).slice(0, limit);
}

/** Status dot and word for the Jobs table. Colour is never the only signal. */
export function stateLook(state: string): { label: string; color: string } {
  switch (state) {
    case "running":
      return { label: "Running", color: COLORS.cyan };
    case "queued":
      return { label: "Waiting", color: COLORS.violet };
    case "scheduled":
      return { label: "Later", color: COLORS.violet };
    case "done":
      return { label: "Done", color: COLORS.green };
    case "failed":
      return { label: "Failed", color: COLORS.red };
    default:
      return { label: "Stopped", color: COLORS.grey };
  }
}

/** "Wired · 4 ms · 112 MB/s" from what the Mac knows about the link. */
export function linkLine(kind: string | undefined, latencyMs: number | null | undefined, mbps: number | null | undefined): string {
  const parts: string[] = [];
  if (kind === "ethernet") parts.push("Wired");
  else if (kind === "wifi") parts.push("Wi-Fi");
  if (latencyMs != null) parts.push(`${Math.max(1, Math.round(latencyMs))} ms`);
  if (mbps) parts.push(`${Math.round(mbps / 8)} MB/s`);
  return parts.join(" · ");
}

/** The GPU's short name: "NVIDIA GeForce RTX 3090" -> "RTX 3090". */
export function gpuShort(name: string | undefined): string {
  if (!name) return "GPU";
  return name.replace(/^NVIDIA\s+/i, "").replace(/^GeForce\s+/i, "").trim() || name;
}

/** Points for an SVG polyline: `values` (0-100) spread across `w`, `h` high, with `pad` at the top. */
export function sparkPoints(values: number[], w: number, h: number, pad = 2): string {
  if (values.length === 0) return "";
  const n = Math.max(values.length - 1, 1);
  return values
    .map((v, i) => `${((i * w) / n).toFixed(1)},${(h - pad - (Math.max(0, Math.min(100, v)) / 100) * (h - pad * 2)).toFixed(1)}`)
    .join(" ");
}
