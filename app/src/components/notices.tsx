// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** A notice card with a close button, and the bell in the sidebar that keeps the closed ones. */
import { useEffect, useRef, useState } from "react";
import { useNotices, type Notice } from "../lib/notices";

function X() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" aria-hidden>
      <path d="M6 6l12 12M18 6L6 18" />
    </svg>
  );
}

function BellIcon() {
  return (
    <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d="M6 8a6 6 0 0 1 12 0c0 7 3 8 3 8H3s3-1 3-8" />
      <path d="M10.3 20a2 2 0 0 0 3.4 0" />
    </svg>
  );
}

/** One notice on the Status page. × closes it (it moves to the bell). */
export function NoticeCard({ n }: { n: Notice }) {
  const { close } = useNotices();
  return (
    <section className={`v2-notice pb-glass pb-rise ${n.tone}`} aria-label={n.title}>
      <div className="top">
        <span className="label-caps">{n.kicker}</span>
        <button className="x pb-press" aria-label={`Close: ${n.title}. It stays in the bell.`} title="Close (kept in the bell)" onClick={() => close(n.id)}>
          <X />
        </button>
      </div>
      <b className="title">{n.title}</b>
      <p className="body">{n.body}</p>
      {n.action && (
        <div>
          <button className="out-btn pb-press" onClick={n.action.run}>{n.action.label}</button>
        </div>
      )}
      {n.done && (
        <div>
          <button className="out-btn pb-press" onClick={() => close(n.id)}>{n.done}</button>
        </div>
      )}
    </section>
  );
}

/** The open notices, for the top of the Status page. */
export function OpenNotices() {
  const { open } = useNotices();
  if (open.length === 0) return null;
  return (
    <div className="v2-notices">
      {open.map((n) => (
        <NoticeCard key={n.id} n={n} />
      ))}
    </div>
  );
}

/** Bell next to "PC Bridge": the badge counts closed notices; the list can show them again. */
export function NoticeBell() {
  const { closed, open, reopen, clear, clearAll } = useNotices();
  const [show, setShow] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!show) return;
    const away = (e: MouseEvent) => box.current && !box.current.contains(e.target as Node) && setShow(false);
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setShow(false);
    window.addEventListener("mousedown", away);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", away);
      window.removeEventListener("keydown", esc);
    };
  }, [show]);
  const n = closed.length;
  return (
    <div className="v2-bell" ref={box}>
      <button
        className="bell-btn pb-press"
        aria-label={n ? `Notices: ${n} closed` : "Notices"}
        aria-expanded={show}
        aria-haspopup="dialog"
        onClick={() => setShow((s) => !s)}
      >
        <BellIcon />
        {n > 0 && <span className="badge">{n}</span>}
      </button>
      {show && (
        <div className="bell-pop pb-glass pb-pop" role="dialog" aria-label="Notices">
          <div className="head">
            <b>Notices</b>
            {n > 0 ? (
              <button className="clear-all pb-press" onClick={clearAll}>Clear all</button>
            ) : (
              open.length > 0 && <span className="sub">{open.length} on Status</span>
            )}
          </div>
          {n === 0 ? (
            <p className="v2-empty">No notices. When you close one on Status, it's kept here until you clear it.</p>
          ) : (
            closed.map((c) => (
              <div key={c.id} className={`item ${c.tone}`}>
                <span className="label-caps">{c.kicker}</span>
                <b>{c.title}</b>
                <p>{c.body}</p>
                <div className="row">
                  {c.action && <button className="out-btn pb-press" onClick={c.action.run}>{c.action.label}</button>}
                  <button className="out-btn pb-press" onClick={() => reopen(c.id)}>Show on Status</button>
                  <button className="out-btn pb-press" onClick={() => clear(c.id)}>Clear</button>
                </div>
              </div>
            ))
          )}
        </div>
      )}
    </div>
  );
}
