// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Words for the time the PC saved (bridge-core router::time_saved, last 7 days). */

export interface TimeSaved {
  saved_secs: number;
  /** PC jobs with a measured Mac time to compare with. */
  jobs: number;
  /** PC jobs left out: the Mac has never run that kind of job often enough to know its time. */
  no_estimate: number;
}

/** Less than this isn't worth a line (and rounds to nothing). */
const MIN_SECS = 60;

/** 9600 → "2 h 40 min"; under an hour to the minute, over an hour to 5 minutes (it's an estimate). */
export function roundedTime(secs: number): string {
  const min = Math.round(secs / 60);
  if (min < 60) return `${min} min`;
  const m5 = Math.round(secs / 300) * 5;
  const h = Math.floor(m5 / 60);
  const m = m5 % 60;
  return m ? `${h} h ${m} min` : `${h} h`;
}

/** The line, or null when there is nothing honest to show. */
export function savedLine(t: TimeSaved | null | undefined): string | null {
  if (!t || !(t.jobs > 0) || !(t.saved_secs >= MIN_SECS) || !isFinite(t.saved_secs)) return null;
  return `In the last 7 days the PC saved you about ${roundedTime(t.saved_secs)} · ${t.jobs} job${t.jobs === 1 ? "" : "s"}`;
}

/** How it was worked out, for the small text and tooltip under the line. */
export function savedHow(t: TimeSaved): string {
  const left =
    t.no_estimate > 0
      ? ` ${t.no_estimate} other PC job${t.no_estimate === 1 ? "" : "s"} had no Mac time to compare with and ${t.no_estimate === 1 ? "isn't" : "aren't"} counted.`
      : "";
  return (
    "For each job that ran on the PC: this Mac's time for that kind of job, measured from at least 3 of its own runs, " +
    "minus the real time it took via the PC (sending files and bringing results back included), never below zero. " +
    "Failed jobs and answers from the PC's cache aren't counted." +
    left
  );
}
