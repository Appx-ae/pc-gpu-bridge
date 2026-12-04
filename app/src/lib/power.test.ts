// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { readPower, sleepSetting, sleptLine, type PcPower } from "./power";

const p = (o: Partial<PcPower>): PcPower => ({
  sleep_when_idle: true,
  sleep_idle_mins: 30,
  wol_confirmed: true,
  slept_secs_week: 0,
  blocker: null,
  ...o,
});

describe("PC sleep when idle", () => {
  it("is hidden for older helpers", () => {
    expect(readPower({})).toBeNull();
    expect(readPower(null)).toBeNull();
    expect(readPower({ power: p({}) })?.sleep_idle_mins).toBe(30);
  });

  it("describes the setting", () => {
    expect(sleepSetting(p({ sleep_when_idle: false }))).toBe("Off");
    expect(sleepSetting(p({}))).toBe("After 30 min with no jobs");
    expect(sleepSetting(p({ sleep_idle_mins: 120 }))).toBe("After 2 h with no jobs");
    expect(sleepSetting(p({ wol_confirmed: false }))).toContain("waits until this Mac has woken the PC once");
  });

  it("shows real time asleep only", () => {
    expect(sleptLine(0)).toBeNull();
    expect(sleptLine(30)).toBeNull();
    expect(sleptLine(45 * 60)).toBe("PC slept 45 min this week");
    expect(sleptLine(6 * 3600)).toBe("PC slept 6 h this week");
    expect(sleptLine(1.5 * 3600)).toBe("PC slept 1.5 h this week");
    expect(sleptLine(26.4 * 3600)).toBe("PC slept 26 h this week");
  });
});
