// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { roundedTime, savedHow, savedLine } from "./timesaved";

describe("time saved", () => {
  it("rounds like a person would", () => {
    expect(roundedTime(9600)).toBe("2 h 40 min");
    expect(roundedTime(60)).toBe("1 min");
    expect(roundedTime(59 * 60 + 20)).toBe("59 min");
    expect(roundedTime(3600 + 1 * 60)).toBe("1 h");
    expect(roundedTime(3600 + 8 * 60)).toBe("1 h 10 min");
  });

  it("shows a line only when there is something real to show", () => {
    expect(savedLine(null)).toBeNull();
    expect(savedLine({ saved_secs: 0, jobs: 4, no_estimate: 0 })).toBeNull();
    expect(savedLine({ saved_secs: 30, jobs: 1, no_estimate: 0 })).toBeNull();
    expect(savedLine({ saved_secs: 5000, jobs: 0, no_estimate: 9 })).toBeNull();
    expect(savedLine({ saved_secs: NaN, jobs: 3, no_estimate: 0 })).toBeNull();
    expect(savedLine({ saved_secs: 9600, jobs: 37, no_estimate: 2 })).toBe(
      "In the last 7 days the PC saved you about 2 h 40 min · 37 jobs",
    );
    expect(savedLine({ saved_secs: 120, jobs: 1, no_estimate: 0 })).toBe("In the last 7 days the PC saved you about 2 min · 1 job");
  });

  it("says how many jobs had no estimate", () => {
    expect(savedHow({ saved_secs: 1, jobs: 1, no_estimate: 0 })).not.toContain("no Mac time");
    expect(savedHow({ saved_secs: 1, jobs: 1, no_estimate: 1 })).toContain("1 other PC job had no Mac time to compare with and isn't counted");
    expect(savedHow({ saved_secs: 1, jobs: 1, no_estimate: 5 })).toContain("5 other PC jobs had no Mac time");
  });
});
