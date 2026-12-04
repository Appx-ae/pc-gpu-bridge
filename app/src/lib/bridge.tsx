// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * One place that asks the bridge for its state, shared by the sidebar, Status, Live activity, Jobs
 * and the menu bar panel. Mac: this Mac's status snapshot plus the PC's job list. Windows: this PC's
 * own status. Everything shown comes from here: no sample data.
 */
import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Platform, type Route } from "./api";
import { usePoll } from "./poll";
import { gpuShort, linkLine, type HistoryRow, type PcJob } from "./live";

export interface Gpu {
  name: string;
  short: string;
  util: number | null;
  vramUsedGb: number | null;
  vramTotalGb: number | null;
  temp: number | null;
  power: number | null;
}

export interface Bridge {
  platform: Platform;
  /** False until the first answer arrives: screens show dashes, not zeros. */
  loaded: boolean;
  paired: boolean;
  reachable: boolean;
  refused: boolean;
  light: "green" | "yellow" | "red";
  route: Route;
  sending: boolean;
  gpu: Gpu | null;
  /** GPU load over the last minute, one value a second (0-100). */
  gpuHistory: number[];
  pcMem: { total_bytes?: number; available_bytes?: number } | null;
  macMem: { total_bytes?: number; available_bytes?: number; pressure?: string } | null;
  pcName: string;
  macName: string;
  macChip: string;
  link: string;
  latencyMs: number | null;
  jobs: PcJob[];
  history: HistoryRow[];
  maxSlots: number;
  warm: { kind: string; label: string }[];
  pcVersion: string;
  /** Paired PCs (1 normally; more once "Add another PC" was used). */
  pcCount: number;
  /** Raw answers, for the parts of the old pages that still read them. */
  raw: any;
}

const EMPTY: Omit<Bridge, "platform"> = {
  loaded: false,
  paired: false,
  reachable: false,
  refused: false,
  light: "yellow",
  route: "auto",
  sending: true,
  gpu: null,
  gpuHistory: [],
  pcMem: null,
  macMem: null,
  pcName: "",
  macName: "",
  macChip: "",
  link: "",
  latencyMs: null,
  jobs: [],
  history: [],
  maxSlots: 1,
  warm: [],
  pcVersion: "",
  pcCount: 1,
  raw: null,
};

function readGpu(g: any): Gpu | null {
  const x = g?.gpus?.[0];
  if (!x) return null;
  const n = (v: any) => (typeof v === "number" && isFinite(v) ? v : null);
  return {
    name: x.name,
    short: gpuShort(x.name),
    util: n(x.utilization),
    vramUsedGb: n(x.vram_used_mb) == null ? null : x.vram_used_mb / 1024,
    vramTotalGb: n(x.vram_total_mb) == null ? null : x.vram_total_mb / 1024,
    temp: n(x.temperature_c),
    power: n(x.power_w),
  };
}

function fromMac(s: any, jobs: any): Omit<Bridge, "platform" | "gpuHistory"> {
  const refused = s.error_kind === "unauthorized";
  return {
    loaded: true,
    paired: !!s.paired,
    reachable: !!s.reachable,
    refused,
    light: s.reachable ? "green" : s.paired && !refused ? "yellow" : "red",
    route: (s.route as Route) || (s.redirect_enabled ? "auto" : "mac"),
    sending: s.route ? s.route !== "mac" : !!s.redirect_enabled,
    gpu: readGpu(s.gpu),
    pcMem: s.pc?.memory ?? null,
    macMem: s.mac_memory ?? null,
    pcName: s.pc_hostname || "",
    macName: s.mac_name || "This Mac",
    macChip: s.mac_chip || "",
    link: linkLine(s.link_kind, s.latency_ms, s.measured_mbps),
    latencyMs: s.latency_ms ?? null,
    jobs: jobs?.pc_jobs ?? [],
    history: jobs?.history ?? [],
    maxSlots: s.pc?.max_parallel_jobs ?? 1,
    warm: s.pc?.warm ?? [],
    pcVersion: s.pc?.version ?? "",
    pcCount: 1 + (typeof s.extra_pcs === "number" ? s.extra_pcs : 0),
    raw: s,
  };
}

function fromWin(s: any): Omit<Bridge, "platform" | "gpuHistory"> {
  const ok = s.agent_running && s.tailscale?.running;
  return {
    ...EMPTY,
    loaded: true,
    paired: true,
    reachable: !!s.agent_running,
    light: ok ? "green" : s.agent_running ? "yellow" : "red",
    route: "auto",
    sending: true,
    gpu: readGpu(s.gpu),
    pcMem: s.status?.memory ?? null,
    macMem: s.status?.peer_memory ?? null,
    pcName: s.tailscale?.self_name || "This PC",
    macName: "Your Mac",
    jobs: s.jobs ?? [],
    maxSlots: s.status?.max_parallel_jobs ?? 1,
    warm: s.status?.warm ?? [],
    pcVersion: s.status?.version ?? "",
    raw: s,
  };
}

/** Poll the bridge every `ms`. `history` keeps GPU samples for helpers that don't send their own. */
export function useBridgeSource(platform: Platform, ms = 2500): Bridge {
  const status = usePoll<any>(
    `v2-status-${platform}`,
    () => (platform === "windows" ? api.winStatus() : api.statusSnapshot()),
    ms,
    (d) => (platform === "windows" ? d.agent_running : d.reachable),
  );
  const jobs = usePoll<any>(`v2-jobs-${platform}`, () => (platform === "windows" ? Promise.resolve(null) : api.jobsList()), ms);
  const own = useRef<number[]>([]);
  const [, bump] = useState(0);
  const s = status.data;
  const fromHelper: number[] | undefined = s?.gpu?.history;
  const util = s?.gpu?.gpus?.[0]?.utilization;
  useEffect(() => {
    if (fromHelper || typeof util !== "number") return;
    own.current = [...own.current, util].slice(-60);
    bump((n) => n + 1);
  }, [s, fromHelper, util]);
  if (!s) return { ...EMPTY, platform, gpuHistory: [] };
  const base = platform === "windows" ? fromWin(s) : fromMac(s, jobs.data);
  return { ...base, platform, gpuHistory: (fromHelper ?? own.current).slice(-60) };
}

const Ctx = createContext<Bridge | null>(null);

export function BridgeProvider({ value, children }: { value: Bridge; children: ReactNode }) {
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useBridge(): Bridge {
  const b = useContext(Ctx);
  if (!b) throw new Error("useBridge outside BridgeProvider");
  return b;
}
