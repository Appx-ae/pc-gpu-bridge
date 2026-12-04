// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useCallback, useState, type ReactNode } from "react";

/**
 * Every wizard step has: what we're doing (one sentence), why it's needed (plain words),
 * a body with a "Do it for me" button or numbered instructions, and an automatic check.
 * `done` controls whether "Next" is enabled; `optional` steps can be skipped.
 */
export interface StepDef {
  id: string;
  title: string;
  what: string;
  why: string;
  optional?: boolean;
  body: (ctx: StepCtx) => ReactNode;
}

export interface StepCtx {
  setDone: (done: boolean) => void;
  done: boolean;
  next: () => void;
}

/** Left rail: the two computers, the link between them, and the checklist of real steps. */
function Rail({ steps, index, platform }: { steps: StepDef[]; index: number; platform: "macos" | "windows" }) {
  const at = (id: string) => steps.findIndex((s) => s.id === id);
  const ts = at("tailscale");
  const pair = at("pair");
  const linked = pair >= 0 && index > pair;
  const thisLit = ts >= 0 && index > ts;
  const onMac = platform !== "windows";
  const macLit = onMac ? thisLit : linked;
  const pcLit = onMac ? linked : thisLit;
  const last = index === steps.length - 1;
  const [chip, tone] = linked
    ? ["Linked", "ok"]
    : index === pair
      ? [onMac ? "Waiting for the code" : "Waiting for your Mac", "wait"]
      : thisLit
        ? ["Private link ready", "wait"]
        : ["Not connected yet", "dim"];
  const ring = (lit: boolean, strong = false) => ({
    borderColor: lit ? (linked ? "#34d399" : "#a78bfa") : strong ? "rgba(255,255,255,.5)" : "rgba(255,255,255,.3)",
    boxShadow: lit ? `0 0 30px ${linked ? "rgba(52,211,153,.45)" : "rgba(167,139,250,.45)"}` : "none",
  });
  return (
    <aside className="rail" aria-label="Setup progress">
      <div className="devs" aria-hidden>
        <div className="col">
          <span className="dev mac" style={ring(macLit, true)} />
          <span className="base" />
          <span className="lbl">{onMac ? "This Mac" : "Your Mac"}</span>
        </div>
        <div className="link">{linked && <span className="pb-beam" />}</div>
        <div className="col">
          <span className={linked && last ? "dev pc pb-halo" : "dev pc"} style={ring(pcLit)} />
          <span className="lbl">{onMac ? "Your PC" : "This PC"}</span>
        </div>
      </div>
      <span className={`wiz-chip ${tone}`} role="status">{chip}</span>
      <ol className={steps.length > 6 ? "checks many" : "checks"}>
        {steps.map((s, i) => {
          const past = i < index;
          const cur = i === index;
          return (
            <li key={s.id} className="c" style={{ opacity: past || cur ? 1 : 0.5 }} aria-current={cur ? "step" : undefined}>
              <span
                className="m"
                style={{
                  background: past ? "rgba(52,211,153,.2)" : cur ? "#a78bfa" : "rgba(255,255,255,.1)",
                  color: past ? "#6ee7b7" : cur ? "#fff" : "rgba(255,255,255,.7)",
                }}
              >
                {past ? "✓" : i + 1}
              </span>
              <span className="ell">{s.title}</span>
            </li>
          );
        })}
      </ol>
    </aside>
  );
}

export function Wizard({
  steps,
  start,
  onStep,
  onFinish,
  platform,
}: {
  steps: StepDef[];
  start: number;
  onStep: (i: number) => void;
  onFinish: () => void;
  platform: "macos" | "windows";
}) {
  const [index, setIndex] = useState(Math.min(start, steps.length - 1));
  const [doneMap, setDoneMap] = useState<Record<string, boolean>>({});
  const step = steps[index];
  const done = !!doneMap[step.id];
  const last = index === steps.length - 1;
  const stepId = step.id;
  // Stable per step, and a no-op when unchanged, so steps can call it from effects safely.
  const setDone = useCallback(
    (d: boolean) => setDoneMap((m) => (m[stepId] === d ? m : { ...m, [stepId]: d })),
    [stepId],
  );

  const go = (i: number) => {
    setIndex(i);
    onStep(i);
  };
  const next = () => (last ? onFinish() : go(index + 1));

  return (
    <div className="v2-wiz-screen">
      <div className="v2-wiz-drag" data-tauri-drag-region />
      <div className="v2-wiz pb-glass pb-rise">
        <Rail steps={steps} index={index} platform={platform} />
        <main className="body" key={step.id}>
          <span className="stepno">Step {index + 1} of {steps.length}</span>
          <h1>{step.title}</h1>
          <p className="lead">{step.what}</p>
          <div className="content pb-rise">{step.body({ setDone, done, next })}</div>
          <p className="why-box"><b>Why:</b> {step.why}</p>
          <nav className="nav">
            <button className="wiz-btn" disabled={index === 0} onClick={() => go(index - 1)}>
              Back
            </button>
            <div className="row">
              {step.optional && !done && (
                <button className="wiz-btn skip" onClick={next}>
                  Skip for now
                </button>
              )}
              <button className={last ? "wiz-btn go ok" : "wiz-btn go"} disabled={!done && !step.optional} onClick={next}>
                {last ? "Start using PC Bridge" : "Continue"}
              </button>
            </div>
          </nav>
        </main>
      </div>
    </div>
  );
}
