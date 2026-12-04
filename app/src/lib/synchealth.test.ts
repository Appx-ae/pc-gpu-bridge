// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { healthWords, needsRestart } from "./synchealth";

describe("copy service health", () => {
  it("asks for a restart only when a side isn't answering or isn't running", () => {
    expect(needsRestart(null)).toEqual([]);
    expect(needsRestart({ mac: null, pc: null })).toEqual([]);
    expect(needsRestart({ mac: { state: "ok", secs: 0.1 }, pc: { state: "slow", secs: 8 } })).toEqual([]);
    expect(needsRestart({ mac: { state: "not_answering", secs: null }, pc: { state: "not_running", secs: null } })).toEqual([
      { side: "mac", state: "not_answering" },
      { side: "pc", state: "not_running" },
    ]);
    // An older PC helper: no PC part at all.
    expect(needsRestart({ mac: { state: "not_running", secs: null }, pc: null })).toEqual([{ side: "mac", state: "not_running" }]);
  });

  it("names the computer and the button", () => {
    expect(healthWords("mac", "not_answering").title).toBe("The copy service on this Mac isn't answering");
    expect(healthWords("mac", "not_answering").button).toBe("Restart it");
    expect(healthWords("pc", "not_running").title).toBe("The copy service on the PC isn't running");
    expect(healthWords("pc", "not_answering").button).toBe("Restart it on the PC");
  });
});
