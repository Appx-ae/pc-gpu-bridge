// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Notices on the Status page (an update that is ready, what is new after one, versions, open Claude sessions, folder copy, names Windows
 * refuses, a stuck copy, a copy service that isn't answering, a PC drive that is almost full, a PC graphics card that is too hot or out of memory during a job). Each one can be closed; closed ones move to the bell next to "PC Bridge"
 * in the sidebar, where they can be read again or put back. A notice whose content changes (a new version, a different number of
 * sessions) gets a new id, so it shows again.
 */
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api, errText } from "./api";
import { copying, forHowLong, listKey, shownName, stuckKind, stuckReason, type BadName, type SyncFolder } from "./copywatch";
import { usePoll } from "./poll";
import { healthWords, needsRestart, type Side, type SyncHealth } from "./synchealth";
import { useBridge } from "./bridge";
import { restartToUpdate, useUpdateReady } from "./update";
import { driveLine, driveName, lowSpace, readDisk, size } from "./disk";
import { gpuWarningText, readGpuWarnings } from "./gpuwarn";

export interface Notice {
  id: string;
  tone: "info" | "amber";
  kicker: string;
  title: string;
  body: ReactNode;
  /** A button or link under the text, e.g. "Open Settings". */
  action?: { label: string; run: () => void };
  /** The words on a button that closes the notice, for one that is meant to be read once. */
  done?: string;
}

/** Names listed in the notice; the rest are counted. */
const SHOW_NAMES = 5;
/** The Mac stops looking after this many (bridge-core winnames::MAX_HITS). */
const MAX_NAMES = 200;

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

/** Every notice that applies right now, built from the bridge's real state. On Windows only those about updates. */
function useCurrentNotices(): Notice[] {
  const b = useBridge();
  const mac = b.platform !== "windows";
  const [macVersion, setMacVersion] = useState("");
  const [whatsNew, setWhatsNew] = useState<Awaited<ReturnType<typeof api.whatsNew>>>(null);
  useEffect(() => {
    api.whatsNew().then(setWhatsNew).catch(() => setWhatsNew(null));
    if (!mac) return;
    api.appInfo().then((i) => setMacVersion(i.version)).catch(() => {});
  }, [mac]);
  const updateReady = useUpdateReady();
  // Cheap: answers from the Mac's last background look (once an hour at most).
  const { data: badNames, reload: reloadBadNames } = usePoll(
    "bad-names",
    () => (mac ? api.badNames() : Promise.resolve([] as BadName[])),
    30000,
  );
  const { data: stale } = usePoll(
    "stale-sessions",
    () => (mac ? api.staleClaudeSessions() : Promise.resolve({ code: 0, desktop: false })),
    30000,
  );

  const out: Notice[] = [];
  if (updateReady) {
    out.push({
      id: `update-ready:${updateReady}`,
      tone: "info",
      kicker: "Update",
      title: `PC Bridge ${updateReady} is ready`,
      body: <RestartToUpdate version={updateReady} />,
    });
  }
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
          <span className="v2-news">
            {whatsNew.items.map((n, i) => (
              <span key={i}>
                {n.title && <b>{n.title}</b>}
                {n.text}
              </span>
            ))}
          </span>
        </>
      ),
      done: "Continue",
    });
  }
  if (!mac) return out;
  if (b.reachable && b.pcVersion && macVersion && b.pcVersion !== macVersion) {
    out.push({
      id: `versions:${b.pcVersion}:${macVersion}`,
      tone: "info",
      kicker: "Versions",
      title: "The PC and this Mac have different versions",
      body: (
        <>
          The PC has PC Bridge {b.pcVersion}, this Mac {macVersion}. Each one updates itself: it checks every hour and
          waits until no job is running and its window is closed or nobody has used that computer for 10 minutes. To update the PC now, open PC Bridge there → Settings → Check for updates now.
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
  if (badNames && badNames.length > 0) {
    out.push({
      id: `badnames:${listKey(badNames.map((n) => `${n.folder}/${n.path}`))}`,
      tone: "amber",
      kicker: "Folder copy",
      title: "Some names can't be copied to Windows",
      body: <BadNameList items={badNames} reload={reloadBadNames} />,
    });
  }
  for (const { side, state } of needsRestart(b.raw?.sync_health as SyncHealth | undefined)) {
    const w = healthWords(side, state);
    out.push({
      id: `synchealth:${side}:${state}`,
      tone: "amber",
      kicker: "Folder copy",
      title: w.title,
      body: <RestartSync side={side} text={w.body} button={w.button} />,
    });
  }
  // Shown only while the condition holds (found by the Mac's background check).
  for (const w of b.reachable ? readGpuWarnings(b.raw) : []) {
    const t = gpuWarningText(w);
    out.push({ id: `gpu-warn:${w.kind}:${w.since}`, tone: "amber", kicker: "PC graphics card", title: t.title, body: t.body });
  }
  const disk = b.reachable ? readDisk(b.raw?.pc) : null;
  if (disk?.root_drive && lowSpace(disk.root_drive)) {
    const own = disk.reclaim.total_bytes;
    out.push({
      id: `pc-disk-low:${driveName(disk.root_drive.path)}`,
      tone: "amber",
      kicker: "PC disk",
      title: "The PC's drive is almost full",
      body: (
        <>
          {driveLine(disk.root_drive)}. Jobs that write big files may fail.{" "}
          {own > 0
            ? `PC Bridge can free ${size(own)} of its own old files: Settings → PC storage → Clean up.`
            : "Free some space on the PC to keep jobs running."}
        </>
      ),
    });
  }
  const all = ((b.raw?.sync as SyncFolder[] | undefined) ?? []).filter(copying);
  const stuck = all.filter((f) => f.stuck);
  const sync = all.filter((f) => !f.stuck);
  if (stuck.length > 0) {
    out.push({
      id: `sync-stuck:${stuck.map((f) => `${f.name}:${stuckKind(f)}`).join("|")}`,
      tone: "amber",
      kicker: "Folder copy",
      title: "Copying is stuck",
      body: (
        <>
          {stuck.map((f) => (
            <span key={f.name} className="v2-stuck">
              <b>{f.name}</b>: {Math.floor(f.percent ?? 0)}%, {Number(f.need_files).toLocaleString()} file
              {f.need_files === 1 ? " hasn't" : "s haven't"} reached the PC
              {f.stuck_since ? ` ${forHowLong(f.stuck_since)}` : ""}. {stuckReason(f)}
            </span>
          ))}
        </>
      ),
    });
  }
  if (sync.length > 0) {
    out.push({
      id: "sync",
      tone: "info",
      kicker: "Folder copy",
      title: "Copying folders to the PC",
      body: (
        <>
          {sync.map((f) => `${f.name}: ${Math.floor(f.percent ?? 0)}%, ${Number(f.need_files).toLocaleString()} files to go`).join(" · ")}.
          {" "}Jobs send the files they need themselves, so they don't have to wait for this.
        </>
      ),
    });
  }
  return out;
}

/** The update notice's text and its restart button. */
function RestartToUpdate({ version }: { version: string }) {
  const [msg, setMsg] = useState("");
  return (
    <>
      It takes a few seconds. Or leave it: PC Bridge updates by itself once no job is running and this window is closed or nobody has used this computer for 10 minutes.
      <span className="v2-restart">
        <button className="out-btn pb-press" onClick={() => void restartToUpdate().then(setMsg)}>
          Restart to update to {version}
        </button>
      </span>
      {msg && <span className="v2-more">{msg}</span>}
    </>
  );
}

/** The copy service notice's text and its restart button (it only ever restarts on a click). */
function RestartSync({ side, text, button }: { side: Side; text: string; button: string }) {
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const [err, setErr] = useState("");
  const restart = () => {
    setBusy(true);
    setErr("");
    setMsg("");
    (side === "mac" ? api.restartMacSync().then(() => "Restarted. This notice goes away at the next check if it's answering.") : api.restartPcSync())
      .then(setMsg)
      .catch((e) => setErr(errText(e)))
      .finally(() => setBusy(false));
  };
  return (
    <>
      {text}
      <span className="v2-restart">
        <button className="out-btn pb-press" disabled={busy} onClick={restart}>
          {busy ? "Restarting…" : button}
        </button>
      </span>
      {msg && <span className="v2-more">{msg}</span>}
      {err && <span className="v2-err">{err}</span>}
    </>
  );
}

/** The refused names, a few at a time, each with a Rename button (only ever renamed on a click). */
function BadNameList({ items, reload }: { items: BadName[]; reload: () => void }) {
  const [busy, setBusy] = useState("");
  const [err, setErr] = useState("");
  const shown = items.slice(0, SHOW_NAMES);
  const more = items.length - shown.length;
  const rename = (n: BadName) => {
    const key = `${n.folder}/${n.path}`;
    setBusy(key);
    setErr("");
    api
      .renameBadName(n.folder, n.path)
      .then(() => reload())
      .catch((e) => setErr(errText(e)))
      .finally(() => setBusy(""));
  };
  return (
    <>
      Windows doesn't allow these names, so they never reach the PC. Renaming changes the name on this Mac too.
      <span className="v2-badnames">
        {shown.map((n) => {
          const key = `${n.folder}/${n.path}`;
          return (
            <span key={key} className="row">
              <span className="what">
                <b>{shownName(n.path)}</b> in {n.folder}
                {n.path.includes("/") ? `/${n.path.slice(0, n.path.lastIndexOf("/"))}` : ""} {n.reason}.
              </span>
              <button className="out-btn pb-press" disabled={busy !== ""} onClick={() => rename(n)}>
                {busy === key ? "Renaming…" : `Rename to “${n.suggested_name}”`}
              </button>
            </span>
          );
        })}
      </span>
      {more > 0 && <span className="v2-more">… and {more}{items.length >= MAX_NAMES ? "+" : ""} more.</span>}
      {err && <span className="v2-err">{err}</span>}
    </>
  );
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
  const close = useCallback(
    (id: string) => {
      if (id.startsWith("whatsnew:")) api.dismissWhatsNew().catch(() => {}); // read: not shown after the next start
      setClosed((ids) => (ids.includes(id) ? ids : [...ids, id]));
    },
    [setClosed],
  );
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
