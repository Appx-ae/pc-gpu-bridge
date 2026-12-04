// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { copying, forHowLong, listKey, shownName, stuckKind, stuckReason, type SyncFolder } from "./copywatch";

const base: SyncFolder = { name: "Videos", percent: 99.2, need_bytes: 1000, need_files: 3, stuck: true, stuck_since: 0 };

describe("folder copy words", () => {
  it("counts only folders with data left to send", () => {
    expect(copying(base)).toBe(true);
    expect(copying({ ...base, need_bytes: 0 })).toBe(false);
    expect(copying({ ...base, need_files: 0 })).toBe(false);
    expect(copying({ name: "x", percent: null })).toBe(false);
  });

  it("gives a new key when the list changes, the same one when it doesn't", () => {
    expect(listKey(["a", "b"])).toBe(listKey(["a", "b"]));
    expect(listKey(["a", "b"])).not.toBe(listKey(["a", "c"]));
    expect(listKey(["ab"])).not.toBe(listKey(["a", "b"]));
  });

  it("shows the last part of a path in quotes, keeping a trailing space", () => {
    expect(shownName("Work/SANAZ ")).toBe("“SANAZ ”");
    expect(shownName("nul.txt")).toBe("“nul.txt”");
  });

  it("says how long in plain words", () => {
    expect(forHowLong(0, 60)).toBe("for 1 minute");
    expect(forHowLong(0, 25 * 60)).toBe("for 25 minutes");
    expect(forHowLong(0, 3 * 3600)).toBe("for 3 hours");
    expect(forHowLong(0, 3 * 86400)).toBe("for 3 days");
  });

  it("explains a stuck copy: bad names first, then the PC being away, then waiting files", () => {
    expect(stuckKind({ ...base, bad_names: 2, pc_connected: false })).toBe("names");
    expect(stuckReason({ ...base, bad_names: 2 })).toContain("2 names in this folder can't be used on Windows");
    expect(stuckReason({ ...base, bad_names: 1 })).toContain("1 name in this folder");
    expect(stuckKind({ ...base, pc_connected: false, waiting_on: ["a"] })).toBe("offline");
    expect(stuckReason({ ...base, pc_connected: false })).toContain("may be asleep");
    expect(stuckReason({ ...base, pc_connected: true, waiting_on: ["clips/big.mov"] })).toContain("“big.mov”");
    expect(stuckKind({ ...base, pc_connected: true, waiting_on: [] })).toBe("unknown");
    expect(stuckReason(base)).toContain("out of disk space");
  });
});
