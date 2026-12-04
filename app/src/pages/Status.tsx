// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { usePoll } from "../lib/poll";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errText } from "../lib/api";
import { gb } from "../lib/format";
import { jobLabel } from "../lib/format";
import { useBridge, type Bridge } from "../lib/bridge";
import { Card, Icon, Pill, Track } from "../components/ui";
import { Bar, num } from "../components/v2";

export function Checking({ text }: { text: string }) {
  return <p className="muted checking"><span className="spinner" /> {text}</p>;
}

function SyncCard({ sync }: { sync: any[] | undefined }) {
  if (!sync || sync.length === 0) return null;
  return (
    <Card title="Folder copy to the PC" kicker="SYNC" icon="folder">
      {sync.map((f) =>
        f.percent == null ? (
          <p key={f.name} className="muted">{f.name}: not running right now (it restarts within a minute).</p>
        ) : f.need_files === 0 ? (
          <div key={f.name} className="sync-row membar-head">
            <strong className="one-line" title={f.name}>{f.name}</strong>
            <Pill tone="teal" icon="check">Synced</Pill>
          </div>
        ) : (
          <div key={f.name} className="sync-row">
            <div className="membar-head">
              <strong className="one-line" title={f.name}>{f.name}</strong>
              <span className="num">{Math.floor(f.percent)}%</span>
            </div>
            <Track value={f.percent / 100} tone="teal" />
            <p className="muted small">
              {f.need_files.toLocaleString()} files ({gb(f.need_bytes)}) still to copy. Jobs send the files they need
              themselves, so they don't have to wait for this.
            </p>
          </div>
        ),
      )}
    </Card>
  );
}

function WhatsNewCard() {
  const [n, setN] = useState<Awaited<ReturnType<typeof api.whatsNew>>>(null);
  useEffect(() => {
    api.whatsNew().then(setN).catch(() => setN(null));
  }, []);
  if (!n) return null;
  const close = () => api.dismissWhatsNew().finally(() => setN(null));
  return (
    <Card title={`Updated to ${n.version}`} kicker="WHAT'S NEW" icon="spark" className="callout-card" actions={<button className="btn small ghost" onClick={close}>Got it</button>}>
      <p>
        PC Bridge updated itself{n.previous ? ` from ${n.previous}` : ""}.{" "}
        {n.refreshed.length > 0 ? `Claude's setup was refreshed too (${n.refreshed.join(", ")}).` : ""}
      </p>
      <p><button className="btn small" onClick={() => openUrl(n.notes_url)}><Icon name="open" size={13} /> See what's new</button></p>
    </Card>
  );
}

function OpenSessionsCard() {
  const { data: s } = usePoll("stale-sessions", () => api.staleClaudeSessions(), 30000);
  if (!s || (s.code === 0 && !s.desktop)) return null;
  const parts = [
    s.code > 0 ? `${s.code} Claude Code session${s.code === 1 ? " was" : "s were"}` : "",
    s.desktop ? `Claude Desktop was` : "",
  ].filter(Boolean);
  return (
    <Card title="Start a new Claude session" kicker="ACTION NEEDED" icon="alert" className="callout-card amber">
      <p>
        {parts.join(" and ")} already open before PC Bridge's Claude setup changed. They keep the old setup and
        won't see PC Bridge's newest tools until you start a new session{s.desktop ? " (Claude Desktop: quit it and open it again)" : ""}.
      </p>
    </Card>
  );
}

function VersionNote({ pcVersion, macVersion }: { pcVersion?: string; macVersion: string }) {
  if (!pcVersion || !macVersion || pcVersion === macVersion) return null;
  return (
    <p className="callout small">
      The PC has PC Bridge {pcVersion}, this Mac {macVersion}. Each one updates itself: it checks every hour and waits
      until no job is running. To update the PC now, open PC Bridge there → Settings → Check for updates now.
    </p>
  );
}

/** The curve between the two cards: from the Mac card's right edge to the PC card's left edge. */
function curve(w: number): string {
  const a = 220, b = Math.max(a + 200, w - 220);
  return `M${a} 125 C${a + 180} 20 ${b - 180} 230 ${b} 125`;
}
function back(w: number): string {
  const a = 220, b = Math.max(a + 200, w - 220);
  return `M${b} 125 C${b - 180} 230 ${a + 180} 20 ${a} 125`;
}

function pressureLine(p?: string): [string, string] {
  if (p === "critical") return ["Memory pressure high", "tone-warn"];
  if (p === "warn") return ["Memory filling up", "tone-warn"];
  if (p) return ["Memory is fine", "tone-ok"];
  return ["", ""];
}

function DeviceLink() {
  const b = useBridge();
  const ref = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(924);
  const [msg, setMsg] = useState("");
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(el.clientWidth));
    ro.observe(el);
    setW(el.clientWidth);
    return () => ro.disconnect();
  }, []);
  const win = b.platform === "windows";
  const live = b.reachable && b.sending;
  const ramGb = (m: { total_bytes?: number } | null) => (m?.total_bytes ? Math.round(m.total_bytes / 1024 ** 3) : null);
  const macRam = ramGb(b.macMem);
  const pcRam = ramGb(b.pcMem);
  const [macLine, macTone] = pressureLine(b.macMem?.pressure);
  const macDetail = win ? (macRam ? `${macRam} GB RAM` : "Sends jobs to this PC") : [b.macChip, macRam && `${macRam} GB`].filter(Boolean).join(" · ") || "This Mac";
  const pcDetail = [b.gpu?.short, b.gpu?.vramTotalGb && `${Math.round(b.gpu.vramTotalGb)} GB`, pcRam && `${pcRam} GB RAM`].filter(Boolean).join(" · ") || (b.loaded ? "Details appear once it answers" : "–");
  let pcLine: [string, string];
  if (!b.loaded) pcLine = ["Checking…", "tone-dim"];
  else if (win) pcLine = b.light === "green" ? ["Ready for jobs from your Mac", "tone-ok"] : b.light === "yellow" ? ["Tailscale is off: the Mac can't reach this PC", "tone-warn"] : ["The PC Bridge helper isn't running", "tone-bad"];
  else if (b.refused) pcLine = ["Pairing refused · run setup again", "tone-bad"];
  else if (!b.paired) pcLine = ["Not paired yet", "tone-dim"];
  else if (!b.reachable) pcLine = ["Asleep or offline · wakes for the next job", "tone-warn"];
  else if (!b.sending) pcLine = ["Idle · jobs stay on Mac", "tone-dim"];
  else pcLine = [["Connected", b.link || null].filter(Boolean).join(" · "), "tone-ok"];
  return (
    <div className="v2-link pb-rise" ref={ref}>
      <svg className="curve" viewBox={`0 0 ${w} 250`} aria-hidden>
        <path d={curve(w)} fill="none" stroke="rgba(255,255,255,.18)" strokeWidth="2" strokeDasharray="4 8" />
      </svg>
      {live && (
        <div className="packets" aria-hidden>
          <span className="pb-packet" style={{ offsetPath: `path('${curve(w)}')`, background: "#a78bfa", boxShadow: "0 0 16px #a78bfa" }} />
          <span className="pb-packet" style={{ offsetPath: `path('${curve(w)}')`, background: "#38bdf8", boxShadow: "0 0 16px #38bdf8", animationDelay: "-.8s" }} />
          <span className="pb-packet" style={{ offsetPath: `path('${back(w)}')`, background: "#34d399", boxShadow: "0 0 16px #34d399", animationDelay: "-1.6s" }} />
        </div>
      )}
      <div className="v2-dev pb-glass">
        <span className="label-caps">The brain</span>
        <span className="name ell" title={b.macName}>{win ? "Your Mac" : b.macName || "This Mac"}</span>
        <span className="detail ell">{macDetail}</span>
        {macLine && <span className={`line ${macTone}`}>{macLine}</span>}
      </div>
      <div className={b.reachable ? "v2-dev pb-glass pb-pc-glow" : "v2-dev pb-glass"}>
        <span className="label-caps">The muscle</span>
        <span className="name ell" title={b.pcName}>{b.pcName || (b.paired ? "Your PC" : "No PC yet")}</span>
        <span className="detail ell">{pcDetail}</span>
        <span className={`line ${pcLine[1]}`} role="status">{pcLine[0]}</span>
        {!win && b.paired && !b.reachable && !b.refused && b.loaded && (
          <button className="mini-btn wake pb-press" onClick={() => api.wakePc().then(setMsg).catch((e) => setMsg(errText(e)))}>
            Wake PC
          </button>
        )}
        {msg && <span className="line tone-dim">{msg}</span>}
      </div>
    </div>
  );
}

function Gauges({ b }: { b: Bridge }) {
  const g = b.gpu;
  const used = b.pcMem?.total_bytes && b.pcMem.available_bytes != null ? b.pcMem.total_bytes - b.pcMem.available_bytes : null;
  const total = b.pcMem?.total_bytes ?? null;
  const vramPct = g?.vramUsedGb != null && g.vramTotalGb ? (g.vramUsedGb / g.vramTotalGb) * 100 : null;
  const gauges: [string, string, number | null, string][] = [
    ["GPU load", num(g?.util, 0, "%"), g?.util ?? null, "#a78bfa"],
    ["VRAM", num(g?.vramUsedGb, 1, " GB"), vramPct, "#38bdf8"],
    ["GPU temp", num(g?.temp, 0, "°C"), g?.temp ?? null, "#fbbf24"],
    ["PC memory", used != null && total ? `${Math.round(used / 1024 ** 3)} / ${Math.round(total / 1024 ** 3)} GB` : "–", used != null && total ? (used / total) * 100 : null, "#34d399"],
  ];
  return (
    <div className="v2-gauges">
      {gauges.map(([label, value, pct, c], i) => (
        <div key={label} className="v2-gauge pb-glass pb-rise" style={{ animationDelay: `${0.05 * (i + 1)}s` }}>
          <span className="lbl">{label}</span>
          <span className="val">{value}</span>
          <Bar pct={pct} color={c} />
        </div>
      ))}
    </div>
  );
}

function WhyPanel({ b }: { b: Bridge }) {
  const rows =
    b.platform === "windows"
      ? b.jobs.filter((j) => j.reason).slice(0, 4).map((j) => ({ where: "pc", cmd: jobLabel(j.name), why: j.reason as string }))
      : b.history.filter((h) => h.reason).slice(0, 4).map((h) => ({ where: h.target, cmd: jobLabel(h.name || h.tool), why: h.reason as string }));
  return (
    <div className="v2-why pb-glass pb-rise" style={{ animationDelay: ".3s" }}>
      <span className="label-caps">Why each job went where</span>
      {rows.length === 0 ? (
        <span className="v2-empty">{b.loaded ? "The reason for each job shows here once it has run." : "–"}</span>
      ) : (
        rows.map((r, i) => (
          <div key={i} className="row">
            <span className={r.where === "pc" ? "where-pill pc" : "where-pill mac"}>{r.where === "pc" ? "PC" : "Mac"}</span>
            <span className="cmd ell" title={r.cmd}>{r.cmd}</span>
            <span className="reason ell" title={r.why}>{r.why}</span>
          </div>
        ))
      )}
    </div>
  );
}

function MacNotes() {
  const b = useBridge();
  const [macVersion, setMacVersion] = useState("");
  useEffect(() => {
    api.appInfo().then((i) => setMacVersion(i.version)).catch(() => {});
  }, []);
  const sync = b.raw?.sync as any[] | undefined;
  const syncing = sync?.some((f) => f.percent != null && f.need_files > 0);
  return (
    <>
      {b.reachable && b.pcVersion && macVersion && b.pcVersion !== macVersion && <VersionNote pcVersion={b.pcVersion} macVersion={macVersion} />}
      <WhatsNewCard />
      <OpenSessionsCard />
      {syncing && <SyncCard sync={sync} />}
    </>
  );
}

export function Status() {
  const b = useBridge();
  return (
    <>
      {b.platform !== "windows" && <MacNotes />}
      <DeviceLink />
      <Gauges b={b} />
      <WhyPanel b={b} />
    </>
  );
}
