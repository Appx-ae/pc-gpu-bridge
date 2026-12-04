// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useLayoutEffect, useRef, useState } from "react";
import { api, errText } from "../lib/api";
import { jobLabel } from "../lib/format";
import { useBridge, type Bridge } from "../lib/bridge";
import { OpenNotices } from "../components/notices";
import { Bar, num } from "../components/v2";

export function Checking({ text }: { text: string }) {
  return <p className="muted checking"><span className="spinner" /> {text}</p>;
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

export function Status() {
  const b = useBridge();
  return (
    <>
      <OpenNotices />
      <DeviceLink />
      <Gauges b={b} />
      <WhyPanel b={b} />
    </>
  );
}
