// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Words for the folder-copy notices: names Windows refuses, and copies that stopped moving. */

/** A name in a shared folder that Windows refuses (from the Mac's background check). */
export interface BadName {
  folder: string;
  /** Inside the shared folder, `/` between parts. */
  path: string;
  /** Why, in plain words, e.g. "ends with a space". */
  reason: string;
  suggested_name: string;
}

/** One shared folder's copy to the PC, as in the status snapshot's `sync` list. */
export interface SyncFolder {
  name: string;
  percent: number | null;
  need_bytes?: number;
  need_files?: number;
  stuck?: boolean;
  /** No progress since then (seconds since 1970). */
  stuck_since?: number | null;
  /** Names Windows refuses in this folder. */
  bad_names?: number;
  /** Only known for stuck folders, looked up in the background. */
  pc_connected?: boolean | null;
  waiting_on?: string[];
}

/** Still copying: something left to send. */
export function copying(f: SyncFolder): boolean {
  return f.percent != null && (f.need_files ?? 0) > 0 && (f.need_bytes ?? 0) > 0;
}

/** Short, stable fingerprint of a list, so a notice gets a new id when the list changes. */
export function listKey(parts: string[]): string {
  let h = 5381;
  for (const ch of parts.join("\u0000")) h = ((h * 33) ^ ch.charCodeAt(0)) >>> 0;
  return `${parts.length}-${h.toString(36)}`;
}

/** The name shown for an item: its last part, in quotes so a trailing space or dot is visible. */
export function shownName(path: string): string {
  return `“${path.split("/").pop() ?? path}”`;
}

/** "for 25 minutes" / "for 3 hours" / "for 2 days". */
export function forHowLong(since: number, now = Date.now() / 1000): string {
  const m = Math.max(0, Math.floor((now - since) / 60));
  if (m < 90) return `for ${m} minute${m === 1 ? "" : "s"}`;
  const h = Math.floor(m / 60);
  if (h < 48) return `for ${h} hours`;
  return `for ${Math.floor(h / 24)} days`;
}

export type StuckKind = "names" | "offline" | "waiting" | "unknown";

export function stuckKind(f: SyncFolder): StuckKind {
  if ((f.bad_names ?? 0) > 0) return "names";
  if (f.pc_connected === false) return "offline";
  if ((f.waiting_on?.length ?? 0) > 0) return "waiting";
  return "unknown";
}

/** Why a stuck copy is stuck, or the likely causes when the Mac can't tell. */
export function stuckReason(f: SyncFolder): string {
  const n = f.bad_names ?? 0;
  switch (stuckKind(f)) {
    case "names":
      return `${n === 1 ? "1 name" : `${n} names`} in this folder can't be used on Windows, so ${n === 1 ? "it isn't" : "they aren't"} copied. Rename ${n === 1 ? "it" : "them"} under “Some names can't be copied to Windows”.`;
    case "offline":
      return "The PC isn't connected for folder copying right now. It may be asleep, or PC Bridge isn't running there.";
    case "waiting":
      return `Still waiting on ${f.waiting_on!.map(shownName).join(", ")}. The PC may be out of disk space, or the file may be open in a program there.`;
    default:
      return "The PC may be asleep or out of disk space, or a file may be open in a program there.";
  }
}
