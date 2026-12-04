// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { cleanupConfirmText, cleanupItems, driveLine, freedLine, lowSpace, readDisk, size, usedPct, type Reclaim } from "./disk";

const GB = 1e9;
const reclaim = (o: Partial<Reclaim>): Reclaim => ({
  older_than_days: 7,
  jobs_count: 0,
  jobs_bytes: 0,
  cache_count: 0,
  cache_bytes: 0,
  worker_count: 0,
  worker_bytes: 0,
  total_bytes: 0,
  ...o,
});

describe("PC disk", () => {
  it("formats sizes like Finder", () => {
    expect(size(850e6)).toBe("850 MB");
    expect(size(2.04 * GB)).toBe("2.0 GB");
    expect(size(312.4 * GB)).toBe("312 GB");
    expect(size(1000.2 * GB)).toBe("1 TB");
    expect(size(1.8e12)).toBe("1.8 TB");
    expect(size(512)).toBe("512 bytes");
    expect(size(null)).toBe("–");
  });

  it("describes the drive", () => {
    const d = { path: "D:\\", free_bytes: 312 * GB, total_bytes: 1e12 };
    expect(driveLine(d)).toBe("PC drive D: 312 GB free of 1 TB");
    expect(driveLine({ ...d, path: "/" }, "System drive")).toBe("System drive: 312 GB free of 1 TB");
    expect(usedPct(d)).toBeCloseTo(68.8, 1);
  });

  it("warns under 10 GB or 5% free", () => {
    expect(lowSpace({ path: "D:\\", free_bytes: 9.9 * GB, total_bytes: 100 * GB })).toBe(true);
    expect(lowSpace({ path: "D:\\", free_bytes: 40 * GB, total_bytes: 1000 * GB })).toBe(true); // 4%
    expect(lowSpace({ path: "D:\\", free_bytes: 60 * GB, total_bytes: 1000 * GB })).toBe(false);
    expect(lowSpace({ path: "D:\\", free_bytes: 10 * GB, total_bytes: 100 * GB })).toBe(false);
    expect(lowSpace(null)).toBe(false);
    expect(lowSpace({ path: "D:\\", free_bytes: 0, total_bytes: 0 })).toBe(false);
  });

  it("hides everything for older helpers", () => {
    expect(readDisk({})).toBeNull();
    expect(readDisk(null)).toBeNull();
    expect(readDisk({ disk: { own_bytes: 5, reclaim: reclaim({}) } })?.own_bytes).toBe(5);
  });

  it("says exactly what clean-up deletes", () => {
    const r = reclaim({ jobs_count: 3, jobs_bytes: 1.2 * GB, cache_count: 1, cache_bytes: 500e6, total_bytes: 1.7 * GB });
    expect(cleanupItems(r)).toEqual([
      "3 finished job folders older than 7 days (logs and copies of outputs) · 1.2 GB",
      "1 saved result not reused for 7 days · 500 MB",
    ]);
    const text = cleanupConfirmText(r, "D:\\PCBridge");
    expect(text).toContain("(1.7 GB)");
    expect(text).toContain("anything outside D:\\PCBridge are not touched");
    expect(text).toContain("can't be undone");
    expect(cleanupItems(reclaim({}))).toEqual([]);
    expect(freedLine(1.8 * GB)).toBe("Freed 1.8 GB");
    expect(freedLine(0)).toBe("Nothing needed cleaning up");
  });
});
