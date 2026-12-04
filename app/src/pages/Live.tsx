// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Live activity: the PC's queue as three lanes (Queued, Running, Done today) and a feed of what
 * just happened. Built from the PC's real job list; the PC runs one GPU job at a time, and newer
 * PC helpers run quick checks beside it.
 */
import { useCallback, useEffect, useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { api, errText } from "../lib/api";
import { jobLabel } from "../lib/format";
import { useBridge } from "../lib/bridge";
import { ago, COLORS, feed, laneSummary, lanes, mmss, quietHint, reasonFor, type PcJob } from "../lib/live";
import { Bar, num } from "../components/v2";
import { canRunLater, isHeld, laterLabel } from "../lib/later";
import { jobKey, pcTag } from "../lib/pcs";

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
  api.cancelJob(j.id, j.pc_id).catch((e) => setMsg(errText(e)));
}

type When = "tonight" | "away" | "now";

/** Ask the PC to hold a job (or run it as normal again). */
function schedule(j: PcJob, when: When, setMsg: (s: string) => void, unsupported: () => void) {
  api.scheduleJob(j.id, when, j.pc_id).catch((e) => {
    const t = errText(e);
    // An older PC helper has no such endpoint: hide the menu instead of showing an error.
    if (/Not Found$/.test(t)) unsupported();
    else setMsg(t);
  });
}

/** Close the open "Run later" choices on a click outside their card, or on Escape. */
function useCloseOutside(openId: string | null, close: () => void) {
  useEffect(() => {
    if (!openId) return;
    const away = (e: MouseEvent) => {
      const card = (e.target as Element | null)?.closest?.("[data-job]");
      if (card?.getAttribute("data-job") !== openId) close();
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && close();
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", esc);
    };
  }, [openId, close]);
}

export function Live() {
  const b = useBridge();
  const now = useNow();
  const [msg, setMsg] = useState("");
  const [laterOff, setLaterOff] = useState(false);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const closeMenu = useCallback(() => setMenuFor(null), []);
  useCloseOutside(menuFor, closeMenu);
  const L = lanes(b.jobs, now);
  // The Mac's own menu; the PC app's Live page doesn't offer it.
  const later = (j: PcJob) => !laterOff && b.platform !== "windows" && canRunLater(j);
  const pick = (j: PcJob, when: When) => {
    setMenuFor(null);
    schedule(j, when, setMsg, () => setLaterOff(true));
  };
  // Queued and held jobs. "Run later" opens its choices inside the card: a pop-up would be cut
  // off by the lane's scrolling.
  const on = (j: PcJob) => pcTag(j.pc_name, b.pcCount);
  const card = (j: PcJob, meta: string, pos?: number) => (
    <div key={jobKey(j)} className="jcard pb-pop" data-job={jobKey(j)}>
      <div className="top">
        <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
        {pos != null && <span className="ago">#{pos}</span>}
      </div>
      {reasonFor(j, b.history) && <span className="why">{reasonFor(j, b.history)}</span>}
      <div className="row2">
        <span className="meta">{on(j) ? `${on(j)} · ${meta}` : meta}</span>
        <span className="btns">
          {later(j) && (
            <button
              className="mini-btn pb-press"
              aria-haspopup="menu"
              aria-expanded={menuFor === jobKey(j)}
              onClick={() => setMenuFor((m) => (m === jobKey(j) ? null : jobKey(j)))}
            >
              Run later
            </button>
          )}
          <button className="mini-btn stop pb-press" onClick={() => cancel(j, setMsg)}>Cancel</button>
        </span>
      </div>
      {menuFor === jobKey(j) && later(j) && (
        <div className="later-opts" role="menu" aria-label="Run later">
          <button role="menuitem" className="tag" title="1 am on the PC's own clock" onClick={() => pick(j, "tonight")}>Tonight 1 am</button>
          <button role="menuitem" className="tag" title="Once nobody has used the PC's keyboard or mouse for 10 minutes" onClick={() => pick(j, "away")}>When I'm away</button>
          {isHeld(j) && <button role="menuitem" className="tag" onClick={() => pick(j, "now")}>Cancel schedule</button>}
        </div>
      )}
    </div>
  );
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
  const sum = laneSummary(L.running, slots, L.queued.length, L.doneToday);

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
          count={L.queued.length + L.later.length}
          foot={
            <span className="foot">
              {L.queued.length ? "Starts as soon as the slot is free." : L.later.length ? "Held jobs start on their own." : "Nothing waiting."}
            </span>
          }
        >
          {L.later.length > 0 && <span className="label-caps later-head">Later</span>}
          {L.later.map((j) => card(j, laterLabel(j, now)))}
          {L.later.length > 0 && L.queued.length > 0 && <span className="label-caps later-head">Next up</span>}
          {L.queued.map((j, i) => card(j, `waiting ${mmss(now - (j.queued ?? j.created))}`, i + 1))}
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
          {L.running.map((j) => {
            const hint = quietHint(j);
            return (
              <div key={jobKey(j)} className="jcard pb-pop">
                <div className="top">
                  <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
                  {on(j) && <span className="ago">{on(j)}</span>}
                  <span className="pct">{mmss(now - (j.started ?? j.created))}</span>
                </div>
                <Bar pct={100} cls={paused ? "pb-progress-paused" : "pb-progress-running"} h={5} />
                {reasonFor(j, b.history) && <span className="why">{reasonFor(j, b.history)}</span>}
                <div className="row2">
                  {hint ? (
                    <span className="quiet-hint" role="status">{hint}</span>
                  ) : (
                    <span className="meta">{j.lane === "light" ? "Quick check · runs beside GPU jobs" : "Results go to your Mac folder"}</span>
                  )}
                  <button className="mini-btn stop pb-press" onClick={() => cancel(j, setMsg)}>Cancel</button>
                </div>
              </div>
            );
          })}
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
              <div key={jobKey(j)} className="jcard done">
                <div className="top">
                  <span className="nm" title={j.name}>{jobLabel(j.name)}</span>
                  <span className="ago">{on(j) ? `${on(j)} · ` : ""}{ago(j.finished, now)}</span>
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
