// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { gpuWarningText, readGpuWarnings, shortJob } from "./gpuwarn";

describe("GPU warnings", () => {
  it("reads only well-formed warnings", () => {
    expect(readGpuWarnings({})).toEqual([]);
    expect(readGpuWarnings({ gpu_warnings: [{ kind: "temp", value: 88, job_name: "x", since: 1 }, { kind: "fan" }] })).toHaveLength(1);
  });

  it("says what is wrong during which job", () => {
    const t = gpuWarningText({ kind: "temp", value: 88.4, job_name: "ffmpeg -i in.mov out.mp4", since: 0 });
    expect(t.body).toContain("88 °C during “ffmpeg -i in.mov out.mp4”");
    const v = gpuWarningText({ kind: "vram", value: 97.2, job_name: "python train.py", since: 0 });
    expect(v.title).toContain("memory");
    expect(v.body).toContain("97% full");
    expect(shortJob("x".repeat(60))).toBe(`${"x".repeat(40)} …`);
  });
});
