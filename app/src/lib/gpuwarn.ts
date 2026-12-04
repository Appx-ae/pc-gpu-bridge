// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** GPU warnings during PC jobs (found by the Mac app's own background check, see bridge-core gpuwarn). */
import { jobLabel } from "./format";

export interface GpuWarning {
  kind: "temp" | "vram";
  value: number;
  job_name: string;
  since: number;
}

export function readGpuWarnings(raw: any): GpuWarning[] {
  const w = raw?.gpu_warnings;
  return Array.isArray(w) ? w.filter((x) => x && (x.kind === "temp" || x.kind === "vram") && typeof x.value === "number") : [];
}

/** Short job name for a notice: "ffmpeg -i in.mov …". */
export function shortJob(name: string): string {
  const n = jobLabel(name);
  return n.length > 40 ? `${n.slice(0, 40).trimEnd()} …` : n;
}

/** The amber notice's title and text. */
export function gpuWarningText(w: GpuWarning): { title: string; body: string } {
  const job = shortJob(w.job_name);
  if (w.kind === "temp") {
    return {
      title: "The PC's graphics card is very hot",
      body: `It is at ${Math.round(w.value)} °C during “${job}”. It may slow down or stop. Check that the PC's fans aren't blocked.`,
    };
  }
  return {
    title: "The PC's graphics memory is almost full",
    body: `It is ${Math.round(w.value)}% full during “${job}”. The job may slow down or stop; smaller settings (resolution, batch size, model) need less.`,
  };
}
