// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Shared pieces of the v2 screens: switch, Auto / PC / Mac control, bars and the GPU graph. */
import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { Route } from "../lib/api";
import { sparkPoints } from "../lib/live";

/** 44 x 26 on/off switch (violet when on). */
export function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} className="v2-switch" onClick={() => onChange(!on)}>
      <span className="knob" />
    </button>
  );
}

const ROUTES: [Route, string, string][] = [
  ["auto", "Auto", "PC Bridge picks the faster computer for each job"],
  ["pc", "PC", "Every heavy job goes to the PC"],
  ["mac", "Mac", "Nothing is sent to the PC"],
];

/** Auto / PC / Mac: a radio group whose lighter pill slides to the choice (arrow keys move it). */
export function RouteSwitch({ value, onChange }: { value: Route; onChange: (r: Route) => void }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const [pill, setPill] = useState({ left: 3, width: 52 });
  const i = Math.max(0, ROUTES.findIndex(([r]) => r === value));
  useLayoutEffect(() => {
    const b = refs.current[i];
    if (b) setPill({ left: b.offsetLeft, width: b.offsetWidth });
  }, [i]);
  const key = (e: KeyboardEvent) => {
    const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d) return;
    e.preventDefault();
    const n = (i + d + ROUTES.length) % ROUTES.length;
    onChange(ROUTES[n][0]);
    refs.current[n]?.focus();
  };
  return (
    <div className="seg-ctl" role="radiogroup" aria-label="Where heavy jobs go" onKeyDown={key}>
      <span className="pillbg" style={{ left: pill.left, width: pill.width }} aria-hidden />
      {ROUTES.map(([r, label, title], k) => (
        <button
          key={r}
          ref={(el) => (refs.current[k] = el)}
          type="button"
          role="radio"
          aria-checked={r === value}
          tabIndex={r === value ? 0 : -1}
          title={title}
          onClick={() => onChange(r)}
        >
          {label}
        </button>
      ))}
    </div>
  );
}

/** A thin bar; `pct` 0-100; `cls` picks a moving fill (pb-progress-running / -paused). */
export function Bar({ pct, color, cls, h = 6 }: { pct: number | null; color?: string; cls?: string; h?: 5 | 6 }) {
  const w = pct == null ? 0 : Math.max(0, Math.min(100, pct));
  return (
    <span className={h === 5 ? "v2-track t5" : "v2-track"}>
      <span className={["bar-fill", "pb-bar", cls].filter(Boolean).join(" ")} style={{ width: `${w}%`, background: cls ? undefined : color }} />
    </span>
  );
}

/** GPU load over the last minute: a violet line over a fill that fades out (320 x 60). */
export function GpuArea({ values }: { values: number[] }) {
  const id = useId().replace(/:/g, "");
  const pts = sparkPoints(values, 320, 60, 2);
  return (
    <svg viewBox="0 0 320 60" width="100%" height="60" preserveAspectRatio="none" aria-hidden>
      <defs>
        <linearGradient id={`g${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#a78bfa" stopOpacity=".55" />
          <stop offset="1" stopColor="#a78bfa" stopOpacity="0" />
        </linearGradient>
      </defs>
      {values.length > 1 && (
        <>
          <polygon points={`0,60 ${pts} 320,60`} fill={`url(#g${id})`} />
          <polyline points={pts} fill="none" stroke="#c4b5fd" strokeWidth="2" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
        </>
      )}
    </svg>
  );
}

/** A number for display, or a dash while there is no data yet. */
export function num(v: number | null | undefined, digits = 0, unit = ""): string {
  return v == null || !isFinite(v) ? "–" : `${v.toFixed(digits)}${unit}`;
}
