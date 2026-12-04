// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Every job on the PC (newest first), with its output, and on the Mac, where each command ran. */
import { useEffect, useRef, useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { api, errText } from "../lib/api";
import { jobLabel } from "../lib/format";
import { useBridge } from "../lib/bridge";
import { mmss, quietHint, shortAgo, stateLook } from "../lib/live";
import { useNow } from "./Live";
import { previewOutput, type PreviewKind } from "../lib/thumbs";
import { jobKey, pcTag } from "../lib/pcs";

/** Previews already fetched this session (null: none possible), so scrolling back costs nothing. */
const thumbCache = new Map<string, string | null>();

/** A small preview of a finished job's image or video. Made only once the row is on screen, in
 *  the background; a missing or deleted output simply shows nothing. */
function Thumb({ path, kind, onOpen }: { path: string; kind: PreviewKind; onOpen: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const [url, setUrl] = useState<string | null | undefined>(() => thumbCache.get(path));
  useEffect(() => {
    if (url !== undefined || !ref.current) return;
    let cancelled = false;
    const el = ref.current;
    const io = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      io.disconnect();
      api
        .jobThumbnail(path)
        .catch(() => null)
        .then((u) => {
          thumbCache.set(path, u ?? null);
          if (!cancelled) setUrl(u ?? null);
        });
    });
    io.observe(el);
    return () => {
      cancelled = true;
      io.disconnect();
    };
  }, [path, url]);
  if (url === null) return <span className="v2-thumb-slot" aria-hidden />;
  return (
    <button ref={ref} className="v2-thumb pb-press" title="Open the file this job made" aria-label="Open the file this job made" onClick={onOpen}>
      {url && <img src={url} alt="" />}
      {url && kind === "video" && <span className="play" aria-hidden />}
    </button>
  );
}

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
            const live = j.state === "running" || j.state === "queued" || j.state === "scheduled";
            const took = j.state === "running" ? now - (j.started ?? j.created) : j.duration;
            const hint = quietHint(j);
            const preview = previewOutput(j.mac_outputs);
            return (
              <div key={jobKey(j)} className="v2-jobrow">
                {!win &&
                  (j.state === "done" && preview ? (
                    <Thumb path={preview.path} kind={preview.kind} onOpen={() => open(preview.path)} />
                  ) : (
                    // Same space as a preview, so every row's name starts at the same place.
                    <span className="v2-thumb-slot" aria-hidden />
                  ))}
                <span className="nm" title={j.name}>
                  {jobLabel(j.name)}{j.cached ? " · reused" : ""}{pcTag(j.pc_name, b.pcCount) ? ` · ${pcTag(j.pc_name, b.pcCount)}` : ""}
                </span>
                <span className="st" style={{ display: "flex", alignItems: "center", gap: 7 }}>
                  <span className="v2-dot" style={{ background: st.color }} aria-hidden />
                  {st.label}{j.exit_code ? ` · ${j.exit_code}` : ""}
                </span>
                <span className="tm">{j.state === "queued" || j.state === "scheduled" ? "–" : mmss(took)}</span>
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
                  {hint && <span className="quiet-hint" role="status">{hint}</span>}
                  {live && (
                    <button className="out-btn stop pb-press" onClick={() => api.cancelJob(j.id, j.pc_id).catch((e) => setMsg(errText(e)))}>Cancel</button>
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
                <span className="nm" title={h.name || h.tool}>
                  {jobLabel(h.name || h.tool)}{h.target === "pc" && pcTag(h.pc_name, b.pcCount) ? ` · ${pcTag(h.pc_name, b.pcCount)}` : ""}
                </span>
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
