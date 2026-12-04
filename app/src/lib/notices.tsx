// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Notices on the Status page (update, versions, open Claude sessions, folder copy). Each one can be
 * closed; closed ones move to the bell next to "PC Bridge" in the sidebar, where they can be read
 * again or put back. A notice whose content changes (a new version, a different number of
 * sessions) gets a new id, so it shows again.
 */
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import { usePoll } from "./poll";
import { useBridge } from "./bridge";

export interface Notice {
  id: string;
  tone: "info" | "amber";
  kicker: string;
  title: string;
  body: ReactNode;
  /** A button or link under the text, e.g. "See what's new". */
  action?: { label: string; run: () => void };
}

const CLOSED_KEY = "pcb-closed-notices";
const CLEARED_KEY = "pcb-cleared-notices";

function load(key: string): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(key) || "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function save(key: string, ids: string[]) {
  try {
    localStorage.setItem(key, JSON.stringify(ids.slice(-100)));
  } catch {
    /* private mode or storage off: it still works until the app restarts */
  }
}

/** A list of ids kept in local storage. */
function useIdList(key: string) {
  const [ids, setIds] = useState<string[]>(() => load(key));
  const update = useCallback(
    (f: (ids: string[]) => string[]) =>
      setIds((cur) => {
        const next = f(cur);
        save(key, next);
        return next;
      }),
    [key],
  );
  return [ids, update] as const;
}

/** Every notice that applies right now, built from the bridge's real state. Mac only. */
function useCurrentNotices(): Notice[] {
  const b = useBridge();
  const mac = b.platform !== "windows";
  const [macVersion, setMacVersion] = useState("");
  const [whatsNew, setWhatsNew] = useState<Awaited<ReturnType<typeof api.whatsNew>>>(null);
  useEffect(() => {
    if (!mac) return;
    api.appInfo().then((i) => setMacVersion(i.version)).catch(() => {});
    api.whatsNew().then(setWhatsNew).catch(() => setWhatsNew(null));
  }, [mac]);
  const { data: stale } = usePoll(
    "stale-sessions",
    () => (mac ? api.staleClaudeSessions() : Promise.resolve({ code: 0, desktop: false })),
    30000,
  );

  const out: Notice[] = [];
  if (!mac) return out;
  if (whatsNew) {
    out.push({
      id: `whatsnew:${whatsNew.version}`,
      tone: "info",
      kicker: "What's new",
      title: `Updated to ${whatsNew.version}`,
      body: (
        <>
          PC Bridge updated itself{whatsNew.previous ? ` from ${whatsNew.previous}` : ""}.
          {whatsNew.refreshed.length > 0 ? ` Claude's setup was refreshed too (${whatsNew.refreshed.join(", ")}).` : ""}
        </>
      ),
      action: { label: "See what's new", run: () => void import("@tauri-apps/plugin-opener").then((o) => o.openUrl(whatsNew.notes_url)) },
    });
  }
  if (b.reachable && b.pcVersion && macVersion && b.pcVersion !== macVersion) {
    out.push({
      id: `versions:${b.pcVersion}:${macVersion}`,
      tone: "info",
      kicker: "Versions",
      title: "The PC and this Mac have different versions",
      body: (
        <>
          The PC has PC Bridge {b.pcVersion}, this Mac {macVersion}. Each one updates itself: it checks every hour and
          waits until no job is running. To update the PC now, open PC Bridge there → Settings → Check for updates now.
        </>
      ),
    });
  }
  if (stale && (stale.code > 0 || stale.desktop)) {
    const parts = [
      stale.code > 0 ? `${stale.code} Claude Code session${stale.code === 1 ? " was" : "s were"}` : "",
      stale.desktop ? "Claude Desktop was" : "",
    ].filter(Boolean);
    out.push({
      id: `sessions:${stale.code}:${stale.desktop ? 1 : 0}`,
      tone: "amber",
      kicker: "Action needed",
      title: "Start a new Claude session",
      body: (
        <>
          {parts.join(" and ")} already open before PC Bridge's Claude setup changed. They keep the old setup and won't
          see PC Bridge's newest tools until you start a new session
          {stale.desktop ? " (Claude Desktop: quit it and open it again)" : ""}.
        </>
      ),
    });
  }
  const sync = (b.raw?.sync as any[] | undefined)?.filter((f) => f.percent != null && f.need_files > 0) ?? [];
  if (sync.length > 0) {
    out.push({
      id: "sync",
      tone: "info",
      kicker: "Folder copy",
      title: "Copying folders to the PC",
      body: (
        <>
          {sync.map((f) => `${f.name}: ${Math.floor(f.percent)}%, ${Number(f.need_files).toLocaleString()} files to go`).join(" · ")}.
          {" "}Jobs send the files they need themselves, so they don't have to wait for this.
        </>
      ),
    });
  }
  return out;
}

interface Notices {
  /** Shown on the Status page. */
  open: Notice[];
  /** Closed by you, kept in the bell. */
  closed: Notice[];
  close: (id: string) => void;
  reopen: (id: string) => void;
  /** Gone from the bell and Status for good (until its content changes). */
  clear: (id: string) => void;
  clearAll: () => void;
}

const Ctx = createContext<Notices>({ open: [], closed: [], close: () => {}, reopen: () => {}, clear: () => {}, clearAll: () => {} });

export function NoticesProvider({ children }: { children: ReactNode }) {
  const current = useCurrentNotices();
  const [closedIds, setClosed] = useIdList(CLOSED_KEY);
  const [clearedIds, setCleared] = useIdList(CLEARED_KEY);
  const close = useCallback((id: string) => setClosed((ids) => (ids.includes(id) ? ids : [...ids, id])), [setClosed]);
  const reopen = useCallback((id: string) => setClosed((ids) => ids.filter((x) => x !== id)), [setClosed]);
  const clear = useCallback(
    (id: string) => {
      setCleared((ids) => (ids.includes(id) ? ids : [...ids, id]));
      setClosed((ids) => ids.filter((x) => x !== id));
    },
    [setCleared, setClosed],
  );
  const shown = current.filter((n) => !clearedIds.includes(n.id));
  const closed = shown.filter((n) => closedIds.includes(n.id));
  const clearAll = () => closed.forEach((n) => clear(n.id));
  const open = shown.filter((n) => !closedIds.includes(n.id));
  return <Ctx.Provider value={{ open, closed, close, reopen, clear, clearAll }}>{children}</Ctx.Provider>;
}

export function useNotices(): Notices {
  return useContext(Ctx);
}
