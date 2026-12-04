// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** More than one PC: the chips on Status, PC names on job rows, and the "Add another PC" form. */

/** One paired PC as the Mac last saw it (main PC first). */
export interface PcChip {
  id: string;
  name: string;
  main: boolean;
  enabled: boolean;
  online: boolean;
  gpu_pct: number | null;
  queue_depth: number | null;
  running: number | null;
}

/** Status line for a chip: "Off", "Offline", or "GPU 42% · 2 waiting". Unknown parts are left out. */
export function chipLine(c: PcChip): string {
  if (!c.enabled) return "Switched off";
  if (!c.online) return "Offline";
  const parts: string[] = [];
  if (typeof c.gpu_pct === "number" && isFinite(c.gpu_pct)) parts.push(`GPU ${Math.round(c.gpu_pct)}%`);
  if (typeof c.queue_depth === "number") parts.push(c.queue_depth ? `${c.queue_depth} waiting` : "Free");
  return parts.join(" · ") || "Online";
}

/** Chips show only with two or more PCs. */
export function showChips(chips: PcChip[] | null | undefined): boolean {
  return Array.isArray(chips) && chips.length >= 2;
}

/** The PC name to show on a job row: only when several PCs are paired and the row knows it. */
export function pcTag(pcName: string | null | undefined, pcCount: number): string {
  return pcCount > 1 && pcName ? pcName : "";
}

/** A job's key across PCs (two PCs can't be told apart by job id alone). */
export function jobKey(j: { id: string; pc_id?: string | null }): string {
  return j.pc_id ? `${j.pc_id}:${j.id}` : j.id;
}

/** Problem with the "Add another PC" form, or "" when it can be sent. */
export function addPcProblem(host: string, code: string, mainHost: string): string {
  const h = host.trim().replace(/\.$/, "");
  if (!h) return "Type the PC's name or address.";
  if (mainHost && h.toLowerCase() === mainHost.toLowerCase()) return "That's already your main PC.";
  if (code.replace(/\D/g, "").length !== 6) return "The pairing code has 6 digits.";
  return "";
}
