// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { AWAY, canRunLater, laterLabel, laterOrder, timeWords } from "./later";
import type { PcJob } from "./live";

const at = (y: number, mo: number, d: number, h: number, mi = 0) => new Date(y, mo - 1, d, h, mi).getTime() / 1000;
const now = at(2026, 12, 4, 15, 0);
const job = (o: Partial<PcJob>): PcJob => ({ id: "x", name: "ffmpeg", state: "scheduled", created: now - 10, waiting_for: null, ...o });

describe("run later", () => {
  it("says when, like a person would", () => {
    expect(timeWords(at(2026, 12, 5, 1, 0), now)).toBe("Tonight 1:00");
    expect(timeWords(at(2026, 12, 4, 23, 30), now)).toBe("Tonight 23:30");
    expect(timeWords(at(2026, 12, 4, 16, 5), now)).toBe("Today 16:05");
    expect(timeWords(at(2026, 12, 5, 9, 0), now)).toBe("Tomorrow 9:00");
    expect(timeWords(at(2026, 12, 9, 9, 0), now)).toMatch(/9:00$/);
  });

  it("labels held jobs", () => {
    expect(laterLabel(job({ waiting_for: "time", scheduled_for: at(2026, 12, 5, 1) }), now)).toBe("Tonight 1:00");
    expect(laterLabel(job({ waiting_for: "idle", when_idle_mins: 10 }), now)).toBe(AWAY);
    expect(laterLabel(job({ waiting_for: "time", scheduled_for: at(2026, 12, 5, 1), when_idle_mins: 10 }), now)).toBe(
      "Tonight 1:00, then when you're away",
    );
    expect(laterLabel(job({ state: "queued" }), now)).toBe("");
  });

  it("offers the menu only for jobs that haven't started, on helpers that support it", () => {
    expect(canRunLater(job({ state: "queued" }))).toBe(true);
    expect(canRunLater(job({ state: "scheduled" }))).toBe(true);
    expect(canRunLater(job({ state: "running" }))).toBe(false);
    const old: PcJob = { id: "o", name: "a", state: "queued", created: now };
    expect(canRunLater(old)).toBe(false); // an older PC helper: no waiting_for field
  });

  it("orders the Later group soonest first", () => {
    const jobs = [
      job({ id: "idle", waiting_for: "idle", when_idle_mins: 10 }),
      job({ id: "late", waiting_for: "time", scheduled_for: at(2026, 12, 5, 3) }),
      job({ id: "soon", waiting_for: "time", scheduled_for: at(2026, 12, 5, 1) }),
      job({ id: "q", state: "queued" }),
    ];
    expect(laterOrder(jobs).map((j) => j.id)).toEqual(["soon", "late", "idle"]);
  });
});
