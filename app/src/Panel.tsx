// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * The menu bar panel (Mac): opens under the tray icon, closes when it loses focus or on Escape.
 * Auto / PC / Mac, the GPU over the last minute, both memories, what is warm on the PC and four
 * quick actions. Same data as the main window.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, errText, type Route } from "./lib/api";
import { BridgeProvider, useBridgeSource, type Bridge } from "./lib/bridge";
import { COLORS } from "./lib/live";
import { restartToUpdate, useUpdateReady } from "./lib/update";
import { GpuArea, RouteSwitch, num } from "./components/v2";

const ICONS = {
  wake: "M12 2v10M5.6 6.6a8 8 0 1 0 12.8 0",
  jobs: "M3 7h6l2 2h10v10H3z",
  pause: "M8 5v14M16 5v14",
  play: "M7 5l12 7-12 7z",
  settings: "M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M14 4v4M8 10v4M16 16v4",
};

const gb = (b?: number) => (b ? b / 1024 ** 3 : null);

function macTile(b: Bridge): [string, string, string] {
  const p = b.macMem?.pressure;
  if (p === "critical") return ["Pressure high", "#fdba74", b.sending ? "Heavy jobs go to PC" : "Sending to the PC is off"];
  if (p === "warn") return ["Filling up", "#fdba74", b.sending ? "Heavy jobs go to PC" : "Sending to the PC is off"];
  const total = gb(b.macMem?.total_bytes);
  const used = total != null && b.macMem?.available_bytes != null ? total - (gb(b.macMem.available_bytes) ?? 0) : null;
  if (used != null && total) return [`${Math.round(used)} / ${Math.round(total)} GB`, "#6ee7b7", "Room to spare"];
  return ["–", "", ""];
}

function pcTile(b: Bridge): [string, string, string] {
  const total = gb(b.pcMem?.total_bytes);
  const free = gb(b.pcMem?.available_bytes);
  if (total == null || free == null) return ["–", "", b.reachable ? "" : "PC not answering"];
  const used = total - free;
  const share = free / total;
  return [`${Math.round(used)} / ${Math.round(total)} GB`, share > 0.25 ? "#6ee7b7" : "#fdba74", share > 0.5 ? "Plenty of room" : share > 0.25 ? "Room to spare" : "Getting full"];
}

function Act({ label, icon, onClick, pressed }: { label: string; icon: string; onClick: () => void; pressed?: boolean }) {
  return (
    <button className="act pb-press" aria-label={label} aria-pressed={pressed} onClick={onClick}>
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
        <path d={icon} />
      </svg>
      {label}
    </button>
  );
}

function Body() {
  const b = useBridgeSource("macos", 2500);
  const [route, setRoute] = useState<Route | null>(null);
  const [note, setNote] = useState("");
  const card = useRef<HTMLDivElement>(null);
  const shown = route ?? b.route;
  const updateReady = useUpdateReady();
  const paused = shown === "mac";

  useEffect(() => setRoute(null), [b.route]);
  useLayoutEffect(() => {
    const el = card.current;
    if (!el) return;
    const ro = new ResizeObserver(() => api.panelResize(Math.ceil(el.getBoundingClientRect().height)).catch(() => {}));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && api.panelHide();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);

  const pick = (r: Route) => {
    setRoute(r);
    api.setRoute(r).catch((e) => {
      setRoute(null);
      setNote(errText(e));
    });
  };
  const [macV, macC, macN] = macTile(b);
  const [pcV, pcC, pcN] = pcTile(b);
  const dot = !b.loaded ? COLORS.grey : paused ? COLORS.amber : b.reachable ? COLORS.green : COLORS.grey;
  const sub = !b.loaded ? "Checking…" : !b.paired ? "Not paired yet" : !b.reachable ? "PC asleep or offline" : paused ? "Paused · jobs stay on the Mac" : b.link || "Connected";
  const g = b.gpu;

  return (
    <BridgeProvider value={b}>
      <div className="mbp-wrap">
        <div className="mbp pb-glass pb-drop" ref={card}>
          <div className="hdr">
            <span className={dot === COLORS.green ? "v2-dot pb-live-dot" : "v2-dot"} style={{ width: 10, height: 10, marginLeft: 4, background: dot }} aria-hidden />
            <div className="t">
              <b>PC Bridge</b>
              <span role="status">{sub}</span>
            </div>
            <RouteSwitch value={shown} onChange={pick} />
          </div>

          {updateReady && (
            <button className="update pb-press" onClick={() => void restartToUpdate().then(setNote)}>
              Restart to update to {updateReady}
            </button>
          )}

          <div className="gpu">
            <div className="r1">
              <span>{g ? `${g.short} · last 60 s` : "GPU · last 60 s"}</span>
              <b className="big">{num(g?.util, 0, "%")}</b>
            </div>
            <GpuArea values={b.gpuHistory} />
            <div className="r3">
              <span>VRAM {num(g?.vramUsedGb, 1)} / {num(g?.vramTotalGb, 0)} GB</span>
              <span>{num(g?.temp, 0, "°C")}</span>
              <span>{num(g?.power, 0, " W")}</span>
            </div>
          </div>

          <div className="tiles">
            <div className="tile">
              <span className="a">Mac memory</span>
              <span className="b" style={{ color: macC || undefined }}>{macV}</span>
              <span className="c">{macN}</span>
            </div>
            <div className="tile">
              <span className="a">PC memory</span>
              <span className="b" style={{ color: pcC || undefined }}>{pcV}</span>
              <span className="c">{pcN}</span>
            </div>
          </div>

          {b.warm.length > 0 && (
            <div className="warm">
              <span className="label-caps">Warm on PC</span>
              <div className="chips">
                {b.warm.map((w, i) => (
                  <span key={i} className="chip">
                    <span className="v2-dot" style={{ width: 7, height: 7, background: w.kind === "docker" ? COLORS.cyan : COLORS.green }} aria-hidden />
                    {w.label}
                  </span>
                ))}
              </div>
            </div>
          )}

          <div className="actions">
            <Act label="Wake" icon={ICONS.wake} onClick={() => api.wakePc().then(setNote).catch((e) => setNote(errText(e)))} />
            <Act label="Jobs" icon={ICONS.jobs} onClick={() => api.openMainAt("jobs")} />
            <Act label={paused ? "Resume" : "Pause"} icon={paused ? ICONS.play : ICONS.pause} pressed={paused} onClick={() => pick(paused ? "auto" : "mac")} />
            <Act label="Settings" icon={ICONS.settings} onClick={() => api.openMainAt("settings")} />
          </div>
          {note && <span className="note" role="status">{note}</span>}
        </div>
      </div>
    </BridgeProvider>
  );
}

export function Panel() {
  return <Body />;
}
