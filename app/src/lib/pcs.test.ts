// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { addPcProblem, chipLine, jobKey, pcTag, showChips, type PcChip } from "./pcs";

const chip = (o: Partial<PcChip>): PcChip => ({
  id: "x", name: "PC", main: false, enabled: true, online: true, gpu_pct: null, queue_depth: null, running: null, ...o,
});

describe("pcs", () => {
  it("describes a chip from what is known only", () => {
    expect(chipLine(chip({ gpu_pct: 41.6, queue_depth: 2 }))).toBe("GPU 42% · 2 waiting");
    expect(chipLine(chip({ queue_depth: 0 }))).toBe("Free");
    expect(chipLine(chip({}))).toBe("Online");
    expect(chipLine(chip({ online: false, gpu_pct: 10 }))).toBe("Offline");
    expect(chipLine(chip({ enabled: false }))).toBe("Switched off");
  });

  it("shows chips and PC names only with two or more PCs", () => {
    expect(showChips([])).toBe(false);
    expect(showChips(null)).toBe(false);
    expect(showChips([chip({ main: true })])).toBe(false);
    expect(showChips([chip({ main: true }), chip({})])).toBe(true);
    expect(pcTag("STUDIO", 1)).toBe("");
    expect(pcTag("STUDIO", 2)).toBe("STUDIO");
    expect(pcTag(null, 3)).toBe("");
  });

  it("keys jobs per PC", () => {
    expect(jobKey({ id: "a" })).toBe("a");
    expect(jobKey({ id: "a", pc_id: "p1" })).toBe("p1:a");
  });

  it("checks the add form", () => {
    expect(addPcProblem(" ", "123456", "pc")).toMatch(/name or address/);
    expect(addPcProblem("PC.", "123456", "pc")).toMatch(/main PC/);
    expect(addPcProblem("studio", "12 34 5", "pc")).toMatch(/6 digits/);
    expect(addPcProblem("studio", "123 456", "pc")).toBe("");
  });
});
