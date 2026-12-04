// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Live activity: the PC's queue as three lanes (Queued, Running, Done today) and a feed of what
 * just happened. Built from the PC's real job list; the PC runs one job at a time.
 */
import { useEffect, useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { api, errText } from "../lib/api";
import { jobLabel } from "../lib/format";
import { useBridge } from "../lib/bridge";
import { ago, COLORS, feed, lanes, mmss, reasonFor, type PcJob } from "../lib/live";
import { Bar, num } from "../components/v2";

/** The clock, ticking once a second, for elapsed and "x s ago" times. */
export function useNow(ms = 1000): number {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

function Dot({ color, live }: { color: string; live?: boolean }) {
  return <span className={live ? "v2-dot pb-live-dot" : "v2-dot"} style={{ background: color }} aria-hidden />;
}

function Lane({ title, count, children, foot }: { title: string; count: number; children: React.ReactNode; foot?: React.ReactNode }) {
  return (
    <section className="v2-lane" aria-label={`${title}: ${count}`}>
      <div className="head">
        <b>{title}</b>
        <span className="count-pill">{count}</span>
      </div>
      <div className="cards">{children}</div>
      {foot}
    </section>
  );
}

function cancel(j: PcJob, setMsg: (s: string) => void) {
  api.cancelJob(j.id).catch((e) => setMsg(errText(e)));
}

export function Live() {
  const b = useBridge();
  const now = useNow();
  const [msg, setMsg] = useState("");
  const L = lanes(b.jobs, now);
  const events = feed(b.jobs, 4);
  const paused = b.platform !== "windows" && !b.sending;
  const busy = L.running.length > 0;
  const slots = Math.max(1, b.maxSlots);
  const pill = !b.loaded
    ? { text: "Checking…", color: COLORS.grey, live: false }
    : paused
      ? { text: "Paused", color: COLORS.amber, live: false }
      : !b.reachable
        ? { text: "PC offline", color: COLORS.grey, live: false }
        : { text: "Live", color: COLORS.green, live: true };
  const sum = [
    `${L.running.length} of ${slots} slot${slots === 1 ? "" : "s"}`,
    slots === 1 ? "Jobs run one at a time" : null,
    L.queued.length ? `${L.queued.length} waiting` : null,
    `${L.doneToday} done today`,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <>
      <div className="v2-live-head">
        <div className="l">
          <span className="live-pill" role="status">
            <Dot color={pill.color} live={pill.live} />
            {pill.text}
          </span>
          <span className="sum">{sum}</span>
        </div>
        {paused && <span className="sum">Sending is off: running jobs finish, new ones stay on the Mac.</span>}
      </div>
      {msg && <p className="error">{msg}</p>}
      <div className="v2-lanes">
        <Lane
          title="Queued"
          count={L.queued.length}
          foot={<span className="foot">{L.queued.length ? "Starts as soon as the slot is free." : "Nothing waiting."}</span>}
        >
          {L.queued.map((j, i) => (
            <div key={j.id} className="jcard pb-pop">
              <div className="top">
                <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
                <span className="ago">#{i + 1}</span>
              </div>
              {reasonFor(j, b.history) && <span className="why">{reasonFor(j, b.history)}</span>}
              <div className="row2">
                <span className="meta">waiting {mmss(now - (j.queued ?? j.created))}</span>
                <button className="mini-btn stop pb-press" onClick={() => cancel(j, setMsg)}>Cancel</button>
              </div>
            </div>
          ))}
        </Lane>
        <Lane
          title="Running"
          count={L.running.length}
          foot={
            <div className="gpu-now">
              <div className="r">
                <span>GPU {b.gpu?.short ?? ""}</span>
                <span>{num(b.gpu?.util, 0, "%")}{b.gpu?.temp != null ? ` · ${Math.round(b.gpu.temp)}°C` : ""}</span>
              </div>
              <Bar pct={b.gpu?.util ?? null} color={COLORS.violet} h={5} />
            </div>
          }
        >
          {!busy && <span className="v2-empty">{b.reachable ? "The PC is free." : "–"}</span>}
          {L.running.map((j) => (
            <div key={j.id} className="jcard pb-pop">
              <div className="top">
                <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
                <span className="pct">{mmss(now - (j.started ?? j.created))}</span>
              </div>
              <Bar pct={100} cls={paused ? "pb-progress-paused" : "pb-progress-running"} h={5} />
              {reasonFor(j, b.history) && <span className="why">{reasonFor(j, b.history)}</span>}
              <div className="row2">
                <span className="meta">Results go to your Mac folder</span>
                <button className="mini-btn stop pb-press" onClick={() => cancel(j, setMsg)}>Cancel</button>
              </div>
            </div>
          ))}
        </Lane>
        <Lane
          title="Done today"
          count={L.doneToday}
          foot={L.done.length ? <span className="foot">The last {L.done.length} shown. All jobs are on the Jobs tab.</span> : undefined}
        >
          {L.done.length === 0 && <span className="v2-empty">Nothing finished yet today.</span>}
          {L.done.map((j) => {
            const out = j.mac_outputs?.[0];
            const ok = j.state === "done";
            return (
              <div key={j.id} className="jcard done">
                <div className="top">
                  <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
                  <span className="ago">{ago(j.finished, now)}</span>
                </div>
                <div className="row2">
                  <span className={ok ? "result" : j.state === "failed" ? "result bad" : "result dim"}>
                    {ok ? `Done in ${mmss(j.duration)}` : j.state === "failed" ? `Failed${j.exit_code ? ` · code ${j.exit_code}` : ""}` : "Stopped"}
                  </span>
                  {out && b.platform !== "windows" && (
                    <button className="tag" onClick={() => openPath(out).catch((e) => setMsg(errText(e)))}>Open output</button>
                  )}
                  {b.platform === "windows" && j.folder && (
                    <button className="tag" onClick={() => openPath(j.folder as string).catch((e) => setMsg(errText(e)))}>Open folder</button>
                  )}
                </div>
              </div>
            );
          })}
        </Lane>
      </div>
      <div className="v2-feed">
        <span className="label-caps">Just happened</span>
        <div aria-live="polite" aria-relevant="additions" style={{ display: "contents" }}>
          {events.length === 0 && <span className="v2-empty">{b.loaded ? "Jobs show up here as they move." : "–"}</span>}
          {events.map((e) => (
            <div key={e.key} className="ev pb-drop">
              <Dot color={e.color} />
              <span className="txt">
                <span className="nm">{e.name}</span> <span className="what">{e.what}</span>
              </span>
              <span className="ago">{ago(e.t, now)}</span>
            </div>
          ))}
        </div>
      </div>
    </>
  );
}
