// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import {
  ago,
  feed,
  gpuShort,
  laneSummary,
  lanes,
  linkLine,
  mmss,
  quietHint,
  quietMinutes,
  reasonFor,
  sparkPoints,
  startOfToday,
  type PcJob,
} from "./live";

const now = startOfToday(1_765_000_000) + 12 * 3600; // noon, local time
const job = (o: Partial<PcJob>): PcJob => ({ id: "x", name: "ffmpeg -i a.mp4", state: "done", created: now - 100, ...o });

describe("live view", () => {
  it("formats times like the design", () => {
    expect(mmss(72)).toBe("1:12");
    expect(mmss(3725)).toBe("1:02:05");
    expect(ago(now - 2, now)).toBe("just now");
    expect(ago(now - 36, now)).toBe("36 s ago");
    expect(ago(now - 130, now)).toBe("2 min ago");
  });

  it("splits jobs into lanes in queue order and counts today's finished jobs", () => {
    const jobs = [
      job({ id: "q2", state: "queued", queued: now - 5 }),
      job({ id: "q1", state: "queued", queued: now - 50 }),
      job({ id: "r", state: "running", started: now - 17 }),
      job({ id: "d1", finished: now - 30 }),
      job({ id: "f", state: "failed", finished: now - 60 }),
      job({ id: "old", finished: now - 2 * 86400 }),
    ];
    const l = lanes(jobs, now);
    expect(l.queued.map((j) => j.id)).toEqual(["q1", "q2"]);
    expect(l.running.map((j) => j.id)).toEqual(["r"]);
    expect(l.done.map((j) => j.id)).toEqual(["d1", "f"]);
    expect(l.doneToday).toBe(1);
  });

  it("builds the feed from real timestamps, newest first", () => {
    const ev = feed([job({ id: "a", queued: now - 40, started: now - 30, finished: now - 10, duration: 19 })]);
    expect(ev.map((e) => e.what)).toEqual(["finished in 0:19 and went back to the Mac", "started on the PC", "joined the queue"]);
    expect(ev[0].announce).toBe(true);
  });

  it("finds the reason on the job or in the Mac's history", () => {
    expect(reasonFor(job({ reason: "GPU job" }), [])).toBe("GPU job");
    expect(reasonFor(job({ id: "j1" }), [{ ts: 1, tool: "ffmpeg", target: "pc", seconds: 1, pc_job_id: "j1", reason: "From history" }])).toBe("From history");
    expect(reasonFor(job({}), [])).toBe("");
  });

  it("writes the link line and GPU name", () => {
    expect(linkLine("ethernet", 3.6, 896)).toBe("Wired · 4 ms · 112 MB/s");
    expect(linkLine("unknown", null, 0)).toBe("");
    expect(gpuShort("NVIDIA GeForce RTX 3090")).toBe("RTX 3090");
  });

  it("draws sparkline points inside the box", () => {
    expect(sparkPoints([0, 100], 320, 60, 2)).toBe("0.0,58.0 320.0,2.0");
    expect(sparkPoints([], 10, 10)).toBe("");
  });

  it("hints that a running job may be stuck after 5 quiet minutes", () => {
    const run = (o: Partial<PcJob>) => job({ state: "running", started: now - 1000, ...o });
    expect(quietMinutes(run({ quiet_secs: 299 }))).toBeNull();
    expect(quietMinutes(run({ quiet_secs: 300 }))).toBe(5);
    expect(quietHint(run({ quiet_secs: 7 * 60 + 40, last_output: now - 460 }))).toBe("No output for 7 min — it may be stuck");
    // Older PC helpers send neither field; ComfyUI jobs send null: no hint.
    expect(quietHint(run({}))).toBeNull();
    expect(quietHint(run({ quiet_secs: null, last_output: now - 900 }))).toBeNull();
    // Only running jobs.
    expect(quietHint(job({ state: "done", quiet_secs: 900 }))).toBeNull();
    expect(quietHint(job({ state: "queued", quiet_secs: 900 }))).toBeNull();
  });

  it("says when a quick job runs beside the GPU job", () => {
    const r = (id: string, lane?: string) => job({ id, state: "running", lane });
    expect(laneSummary([r("a")], 1, 0, 3)).toBe("1 of 1 slot · Jobs run one at a time · 3 done today");
    expect(laneSummary([r("a", "gpu"), r("b", "light")], 1, 2, 0)).toBe("1 of 1 slot · 1 quick job running alongside · 2 waiting · 0 done today");
    expect(laneSummary([r("b", "light")], 1, 0, 0)).toBe("0 of 1 slot · 1 quick job running alongside · 0 done today");
    expect(laneSummary([], 2, 0, 1)).toBe("0 of 2 slots · 1 done today");
  });
});
