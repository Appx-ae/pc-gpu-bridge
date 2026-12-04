// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * The copy service (Syncthing) health that the Mac checks once a minute in the background, for
 * both computers. The state rules live in bridge-core (syncthing::HealthTracker); this only decides
 * what to say about them.
 */

export type SyncHealthState = "ok" | "slow" | "not_answering" | "not_running";

export interface SideHealth {
  state: SyncHealthState;
  /** Seconds the last answer took (null when it didn't answer). */
  secs: number | null;
}

/** `sync_health` in the Mac's status snapshot. A side is null when nothing is known about it. */
export interface SyncHealth {
  mac: SideHealth | null;
  pc: SideHealth | null;
}

export type Side = "mac" | "pc";

/** Sides whose copy service needs a restart (not answering or not running), Mac first. */
export function needsRestart(h: SyncHealth | null | undefined): { side: Side; state: SyncHealthState }[] {
  const out: { side: Side; state: SyncHealthState }[] = [];
  for (const side of ["mac", "pc"] as const) {
    const s = h?.[side]?.state;
    if (s === "not_answering" || s === "not_running") out.push({ side, state: s });
  }
  return out;
}

export function healthWords(side: Side, state: SyncHealthState): { title: string; body: string; button: string } {
  const where = side === "mac" ? "this Mac" : "the PC";
  const button = side === "mac" ? "Restart it" : "Restart it on the PC";
  if (state === "not_running") {
    return {
      title: `The copy service on ${where} isn't running`,
      body: `Folders aren't being copied between your computers until it runs again. Jobs still send the files they need themselves.`,
      button,
    };
  }
  return {
    title: `The copy service on ${where} isn't answering`,
    body: `It hasn't answered for the last 3 checks (one a minute), so folders may not be copying between your computers. Jobs still send the files they need themselves.`,
    button,
  };
}
