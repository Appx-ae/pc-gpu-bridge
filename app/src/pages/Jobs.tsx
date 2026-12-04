// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Every job on the PC (newest first), with its output, and on the Mac, where each command ran. */
import { useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { api, errText } from "../lib/api";
import { jobLabel } from "../lib/format";
import { useBridge } from "../lib/bridge";
import { mmss, shortAgo, stateLook } from "../lib/live";
import { useNow } from "./Live";

function dirname(p: string): string {
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  return i > 0 ? p.slice(0, i) : p;
}

export function Jobs() {
  const b = useBridge();
  const now = useNow(15000);
  const [msg, setMsg] = useState("");
  const win = b.platform === "windows";
  const jobs = [...b.jobs].sort((x, y) => y.created - x.created);
  const open = (p: string) => openPath(p).catch((e) => setMsg(errText(e)));
  return (
    <>
      {msg && <p className="error">{msg}</p>}
      <div className="v2-jobs pb-rise">
        {!b.loaded ? (
          <p className="v2-empty">–</p>
        ) : jobs.length === 0 ? (
          <p className="v2-empty">No jobs yet. Ask Claude to encode a video or generate an image, and it shows up here.</p>
        ) : (
          jobs.map((j) => {
            const st = stateLook(j.state);
            const out = j.mac_outputs?.[0];
            const live = j.state === "running" || j.state === "queued";
            const took = j.state === "running" ? now - (j.started ?? j.created) : j.duration;
            return (
              <div key={j.id} className="v2-jobrow">
                <span className="nm" title={j.name}>{jobLabel(j.name)}{j.cached ? " · reused" : ""}</span>
                <span className="st" style={{ display: "flex", alignItems: "center", gap: 7 }}>
                  <span className="v2-dot" style={{ background: st.color }} aria-hidden />
                  {st.label}{j.exit_code ? ` · ${j.exit_code}` : ""}
                </span>
                <span className="tm">{j.state === "queued" ? "–" : mmss(took)}</span>
                <span className="tm">{shortAgo(j.created, now)}</span>
                <span className="acts">
                  {win ? (
                    j.folder && <button className="out-btn pb-press" onClick={() => open(j.folder as string)}>Open folder</button>
                  ) : (
                    <>
                      <button className="out-btn pb-press" disabled={!out} title={out ? "Open the file this job made" : "No output on the Mac yet"} onClick={() => out && open(out)}>
                        Open output
                      </button>
                      {out && <button className="out-btn pb-press" onClick={() => open(dirname(out))}>Folder</button>}
                    </>
                  )}
                  {live && (
                    <button className="out-btn stop pb-press" onClick={() => api.cancelJob(j.id).catch((e) => setMsg(errText(e)))}>Cancel</button>
                  )}
                </span>
              </div>
            );
          })
        )}
      </div>
      {!win && b.history.length > 0 && (
        <>
          <span className="label-caps" style={{ marginTop: 6 }}>Where each command ran</span>
          <div className="v2-jobs">
            {b.history.slice(0, 30).map((h, i) => (
              <div key={i} className="v2-jobrow">
                <span className={h.target === "pc" ? "where-pill pc" : "where-pill mac"}>{h.target === "pc" ? "PC" : "Mac"}</span>
                <span className="nm" title={h.name || h.tool}>{jobLabel(h.name || h.tool)}</span>
                <span className="st ell" style={{ width: 260 }} title={h.reason || ""}>{h.reason || ""}</span>
                <span className="tm">{mmss(h.seconds)}</span>
                <span className="tm">{shortAgo(h.ts, now)}</span>
              </div>
            ))}
          </div>
        </>
      )}
    </>
  );
}
