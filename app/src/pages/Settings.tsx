// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useEffect, useState } from "react";
import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { restartToUpdate, useUpdateReady } from "../lib/update";
import { api, errText, type BridgeConfig, type Platform, type WinState } from "../lib/api";
import { ask } from "@tauri-apps/plugin-dialog";
import { Card, CopyBox, Icon, Pill, Toggle, Track } from "../components/ui";
import { ProgramsCard } from "../components/Programs";
import { BUILD } from "../build";
import { LOOKS, currentLook, setLook } from "../lib/look";
import { useBridge } from "../lib/bridge";
import { cleanupConfirmText, driveLine, freedLine, lowSpace, readDisk, size, usedPct, type Drive } from "../lib/disk";
import { usePoll } from "../lib/poll";
import { bySize, comfyLine, deleteConfirmText, fileName, ollamaLine, readModels, validModelName } from "../lib/models";
import { readPower, sleepSetting, sleptLine } from "../lib/power";
import { addPcProblem } from "../lib/pcs";

const LIGHT_LANE_WHY =
  "Short checks that don't use the graphics card (like “where ffmpeg”, “git status” or a PowerShell lookup) run beside a long GPU job instead of waiting behind it. Anything else still waits for the GPU, one job at a time.";

/** Mac: whether the PC runs quick checks beside GPU jobs. Read-only (it's a PC setting); hidden for older PC helpers. */
function QuickChecksRow() {
  const b = useBridge();
  const on = b.raw?.pc?.light_lane;
  if (typeof on !== "boolean") return null;
  return (
    <>
      <dt>Quick checks</dt>
      <dd title={LIGHT_LANE_WHY}>{on ? "Run beside GPU jobs" : "Wait for the GPU, like other jobs"}</dd>
    </>
  );
}

/** Windows: the light-lane switch. Changing it restarts the helper, so it waits until no job is running. */
function QuickChecksToggle() {
  const b = useBridge();
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const on = b.raw?.status?.light_lane;
  if (typeof on !== "boolean") return null;
  const jobsBusy = b.jobs.some((j) => j.state === "running" || j.state === "queued" || j.state === "scheduled");
  const change = async (v: boolean) => {
    if (jobsBusy || busy) return;
    setBusy(true);
    setMsg("Restarting the helper…");
    try {
      await api.winSetLightLane(v);
      setMsg(v ? "Quick checks now run beside GPU jobs." : "Quick checks now wait for the GPU, like other jobs.");
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="stack-switches">
      <Toggle checked={on} onChange={change} label="Run quick checks beside GPU jobs" />
      <p className="muted small">{LIGHT_LANE_WHY}</p>
      {jobsBusy && <p className="muted small">The helper restarts to change this, so you can change it once no job is running or waiting.</p>}
      {msg && <p className="muted small">{msg}</p>}
    </div>
  );
}

const IDLE_SLEEP_WHY =
  "The PC sleeps only when no PC Bridge job is running, waiting or set to run later, nobody has used its keyboard or mouse for that long, and your Mac has woken it at least once (so it can wake it again). A job sent from the Mac wakes the PC by itself.";

/** Mac: the PC's "sleep when idle" setting and how long it slept this week. Read-only; hidden for older helpers. */
function PcSleepRows() {
  const b = useBridge();
  const p = b.reachable ? readPower(b.raw?.pc) : null;
  if (!p) return null;
  const slept = sleptLine(p.slept_secs_week);
  return (
    <>
      <dt>Sleep when idle</dt>
      <dd title={IDLE_SLEEP_WHY}>
        {sleepSetting(p)}
        {slept && <span className="muted small"> · {slept}</span>}
      </dd>
    </>
  );
}

/** Windows: "Put the PC to sleep when PC Bridge is idle" (off by default). Restarts the helper, like the quick-checks switch. */
function IdleSleepToggle() {
  const b = useBridge();
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const p = readPower(b.raw?.status);
  if (!p) return null;
  const jobsBusy = b.jobs.some((j) => j.state === "running" || j.state === "queued" || j.state === "scheduled");
  const change = async (on: boolean, mins: number) => {
    if (jobsBusy || busy) return;
    setBusy(true);
    setMsg("Restarting the helper…");
    try {
      await api.winSetIdleSleep(on, mins);
      setMsg(on ? `The PC will sleep after ${mins} minutes with nothing to do.` : "The PC won't be put to sleep by PC Bridge.");
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const slept = sleptLine(p.slept_secs_week);
  return (
    <div className="stack-switches">
      <Toggle checked={p.sleep_when_idle} onChange={(v) => change(v, p.sleep_idle_mins)} label="Put this PC to sleep when PC Bridge is idle" />
      {p.sleep_when_idle && (
        <label className="field">
          <span>After</span>
          <select value={p.sleep_idle_mins} disabled={jobsBusy || busy} onChange={(e) => change(true, Number(e.target.value))}>
            {[15, 30, 60, 120].map((m) => (
              <option key={m} value={m}>{m < 60 ? `${m} minutes` : `${m / 60} hour${m > 60 ? "s" : ""}`}</option>
            ))}
            {![15, 30, 60, 120].includes(p.sleep_idle_mins) && <option value={p.sleep_idle_mins}>{p.sleep_idle_mins} minutes</option>}
          </select>
        </label>
      )}
      <p className="muted small">{IDLE_SLEEP_WHY}</p>
      {!p.wol_confirmed && (
        <p className="muted small">
          Your Mac hasn't woken this PC yet, so it stays awake for now: if waking didn't work, jobs would find the PC asleep. Press “Wake PC” on the Mac once while this PC sleeps to confirm it works.
        </p>
      )}
      {slept && <p className="muted small">{slept}.</p>}
      {jobsBusy && <p className="muted small">The helper restarts to change this, so you can change it once no job is running or waiting.</p>}
      {msg && <p className="muted small">{msg}</p>}
    </div>
  );
}

/** Mac: Ollama models and ComfyUI model files on the PC, with Delete and "Download an Ollama model". Hidden for older helpers. */
function PcModelsCard() {
  const b = useBridge();
  const { data, reload } = usePoll("pc-models", () => api.pcModels(false).catch(() => null), 30000);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState("");
  const [msg, setMsg] = useState("");
  const m = b.reachable ? readModels(data) : null;
  if (!m) return null;
  const ollama = bySize(m.ollama.models);
  const comfy = m.comfy ? bySize(m.comfy.files) : null;
  const remove = async (kind: "ollama" | "comfy", id: string, label: string, bytes: number) => {
    const ok = await ask(deleteConfirmText(label, bytes, kind), {
      title: "Delete this model?",
      kind: "warning",
      okLabel: "Delete",
      cancelLabel: "Keep",
    });
    if (!ok) return;
    setBusy(id);
    setMsg("");
    try {
      await api.pcModelDelete(kind, id);
      setMsg(`Deleted ${label} · freed ${size(bytes)}`);
      reload();
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy("");
    }
  };
  const pull = async () => {
    const n = name.trim();
    if (!validModelName(n)) {
      setMsg("Type a model name like llama3.2:3b.");
      return;
    }
    setBusy("pull");
    setMsg("");
    try {
      await api.pcModelPull(n);
      setName("");
      setMsg(`Downloading ${n} on the PC. Follow it on Live; it shows here when it's done.`);
      reload();
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy("");
    }
  };
  const SHOW = 50;
  return (
    <Card title="AI models on the PC" kicker="MODELS" icon="chip">
      <details className="model-group">
        <summary>{m.ollama.running ? ollamaLine(ollama) : "Ollama · not running on the PC"}</summary>
        {ollama.length > 0 && (
          <ul className="plain-list model-list">
            {ollama.map((o) => (
              <li key={o.name}>
                <span className="model-name mono">{o.name}</span>
                {o.loaded && <Pill tone="teal">In memory</Pill>}
                <span className="muted small">{size(o.size)}</span>
                <button className="btn small ghost danger" disabled={busy !== ""} onClick={() => remove("ollama", o.name, o.name, o.size)}>
                  {busy === o.name ? "Deleting…" : "Delete"}
                </button>
              </li>
            ))}
          </ul>
        )}
      </details>
      {comfy && (
        <details className="model-group">
          <summary>{comfyLine(comfy)}</summary>
          <ul className="plain-list model-list">
            {comfy.slice(0, SHOW).map((f) => (
              <li key={f.path} title={f.path}>
                <span className="model-name mono">{fileName(f.path)}</span>
                <span className="muted small">{f.folder}</span>
                <span className="muted small">{size(f.size)}</span>
                <button className="btn small ghost danger" disabled={busy !== ""} onClick={() => remove("comfy", f.path, f.path, f.size)}>
                  {busy === f.path ? "Deleting…" : "Delete"}
                </button>
              </li>
            ))}
          </ul>
          {comfy.length > SHOW && <p className="muted small">… and {comfy.length - SHOW} smaller files.</p>}
        </details>
      )}
      <label className="field">
        <span>Download an Ollama model</span>
        <input
          type="text"
          placeholder="llama3.2:3b"
          value={name}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && pull()}
        />
      </label>
      <div className="row">
        <button className="btn" disabled={busy !== "" || !name.trim()} onClick={pull}>
          <Icon name="plus" size={14} /> {busy === "pull" ? "Starting…" : "Download"}
        </button>
      </div>
      {m.pulls.length > 0 && <p className="muted small">Downloading on the PC: {m.pulls.map((p) => p.name.replace(/^download /, "")).join(", ")}</p>}
      {msg && <p className="muted small" role="status">{msg}</p>}
    </Card>
  );
}

function DriveRow({ d, label }: { d: Drive; label?: string }) {
  return (
    <div className="pc-drive">
      <span>{driveLine(d, label)}</span>
      <Track value={usedPct(d) / 100} tone={lowSpace(d) ? "amber" : "sapphire"} />
    </div>
  );
}

/** Mac: the PC's free space and PC Bridge's own files there. Hidden for PC helpers that don't report it. */
function PcStorageCard() {
  const b = useBridge();
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const d = b.reachable ? readDisk(b.raw?.pc) : null;
  if (!d?.root_drive) return null;
  const r = d.reclaim;
  const clean = async () => {
    const ok = await ask(cleanupConfirmText(r, b.raw?.pc?.root ?? ""), {
      title: "Clean up PC Bridge files on the PC?",
      kind: "warning",
      okLabel: "Delete",
      cancelLabel: "Keep",
    });
    if (!ok) return;
    setBusy(true);
    setMsg("");
    try {
      const res = await api.pcCleanup(r.older_than_days);
      setMsg(freedLine(res.freed_bytes) + (res.failed ? ` · ${res.failed} couldn't be deleted (in use on the PC)` : ""));
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card title="PC storage" kicker="DISK" icon="box" actions={lowSpace(d.root_drive) ? <Pill tone="amber">Low space</Pill> : undefined}>
      <DriveRow d={d.root_drive} />
      {d.system_drive && <DriveRow d={d.system_drive} label="System drive" />}
      <p>
        PC Bridge files: {size(d.own_bytes)}
        {r.total_bytes > 0 ? ` · ${size(r.total_bytes)} can be cleaned up` : ""}
      </p>
      <div className="row">
        <button className="btn" disabled={busy || r.total_bytes <= 0} onClick={clean}>
          {busy ? "Cleaning up…" : "Clean up"}
        </button>
      </div>
      <p className="muted small">
        Only PC Bridge's own files older than {r.older_than_days} days: finished job folders, saved results and scratch
        folders. Never your shared folders.
      </p>
      {msg && <p className="muted small" role="status">{msg}</p>}
    </Card>
  );
}

/** Mac: "Encode / Upscale / Transcribe on PC" in Finder's Quick Actions, only added on a click. */
function FinderActionsCard() {
  const [installed, setInstalled] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  useEffect(() => {
    api.finderActionsStatus().then((r) => setInstalled(r.installed)).catch(() => setInstalled(null));
  }, []);
  const act = async (add: boolean) => {
    setBusy(true);
    try {
      setMsg(add ? await api.finderActionsInstall() : await api.finderActionsRemove());
      setInstalled(add);
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card title="Send to PC from Finder" kicker="FINDER" icon="folder" actions={installed ? <Pill tone="teal" icon="check">Added</Pill> : undefined}>
      <p>Right-click a file in Finder → Quick Actions to send it to the PC. The result appears next to the original, and an existing file is never replaced.</p>
      <ul className="plain-list">
        <li><strong>Encode on PC</strong> · a video to H.264 with the PC's graphics card → “name (PC).mp4”</li>
        <li><strong>Upscale on PC</strong> · an image or video resized to twice its size (a sharp resize, not AI) → “name (2x)”</li>
        <li><strong>Transcribe on PC</strong> · speech in an audio file or video to text with Whisper → “name (transcript).txt”. Needs Whisper on the PC.</li>
      </ul>
      <p className="muted small">The file must be in a shared folder. You'll get a notification when each one starts and finishes.</p>
      <div className="row">
        <button className="btn" disabled={busy} onClick={() => act(true)}>
          <Icon name="plus" size={14} /> {installed ? "Add again (after moving PC Bridge)" : "Add PC actions to Finder"}
        </button>
        {installed && <button className="btn ghost" disabled={busy} onClick={() => act(false)}>Remove</button>}
      </div>
      {msg && <p className="muted small">{msg}</p>}
    </Card>
  );
}

function UpdatesCard() {
  const [msg, setMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const ready = useUpdateReady();
  const check = async () => {
    setBusy(true);
    setMsg("Checking…");
    try {
      const r = await api.checkForUpdate();
      setMsg(r.available ? "" : `You have the latest version (${r.current}).`);
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card title="Updates" kicker="SIGNED RELEASES" icon="shield">
      <p>PC Bridge updates itself: it checks a few minutes after it starts and then every hour, and restarts into the new version once no job is running and this window is closed or nobody has used this computer for 10 minutes. Every update is signed, so only real PC Bridge releases are installed.</p>
      {ready ? (
        <button className="btn" onClick={() => void restartToUpdate().then(setMsg)}>Restart to update to {ready}</button>
      ) : (
        <button className="btn" disabled={busy} onClick={check}><Icon name="refresh" size={14} /> Check for updates now</button>
      )}
      {msg && <p className="muted small">{msg}</p>}
    </Card>
  );
}

const HOME = "https://github.com/walidriachy/pc-gpu-bridge";
// A build fingerprint that stays the same across versions, so renamed or resold copies can be traced.
const ORIGIN = "pcbridge-origin-wr-1c8d4870bc08";

function AboutCard() {
  return (
    <Card title="About" kicker="LICENSE" icon="lock">
      <span hidden data-origin={ORIGIN} />
      <p>PC Bridge is free for personal use. Selling it, or using it in a business, needs written permission.</p>
      <p className="muted small">© 2026 walidriachy · PolyForm Noncommercial License 1.0.0 · Build {BUILD.short} ({BUILD.date})</p>
      <p className="muted small">The only official copy comes from <span className="mono">github.com/walidriachy/pc-gpu-bridge</span>. If you paid for PC Bridge, you were sold a copy you can get for free there.</p>
      <button className="btn ghost" onClick={() => openUrl(HOME)}><Icon name="open" size={14} /> Official project page</button>
    </Card>
  );
}

/** Colour style: the glows behind the glass, in this window and the menu bar panel. */
function LookCard() {
  const [look, setCur] = useState(() => currentLook().id);
  return (
    <Card title="Colour style" kicker="LOOK" icon="spark">
      <div className="look-picker" role="radiogroup" aria-label="Colour style">
        {LOOKS.map((l) => (
          <button
            key={l.id}
            role="radio"
            aria-checked={look === l.id}
            className="look-opt pb-press"
            onClick={() => {
              setLook(l.id);
              setCur(l.id);
            }}
          >
            <span
              className="sw"
              aria-hidden
              style={{
                backgroundImage: `radial-gradient(circle at 15% 10%, rgba(${l.glows[0]}, .85), transparent 60%), radial-gradient(circle at 90% 15%, rgba(${l.glows[1]}, .7), transparent 60%), radial-gradient(circle at 55% 110%, rgba(${l.glows[2]}, .65), transparent 60%)`,
              }}
            />
            {l.label}
          </button>
        ))}
      </div>
    </Card>
  );
}

/** Mac: extra PCs (a second PC of your own, or a friend's). Jobs go to the least busy one; the
 *  main PC above keeps every other job. Settings for extras change only through their own buttons. */
function OtherPcsCard({ cfg, reload }: { cfg: BridgeConfig; reload: () => void }) {
  const [adding, setAdding] = useState(false);
  const [host, setHost] = useState("");
  const [code, setCode] = useState("");
  const [peers, setPeers] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const extras = cfg.extra_pcs ?? [];
  useEffect(() => {
    if (!adding) return;
    api
      .tailscaleCheck()
      .then((t) => setPeers((t.peers || []).filter((p: any) => String(p.os).toLowerCase().includes("windows")).map((p: any) => p.dns || p.name)))
      .catch(() => setPeers([]));
  }, [adding]);
  const problem = addPcProblem(host, code, cfg.pc_host);
  const add = async () => {
    if (problem || busy) return;
    setBusy(true);
    setMsg("Pairing…");
    try {
      const r = await api.addExtraPc(host, code);
      setMsg(`${r.name} added. Jobs now go to whichever PC is least busy.`);
      setAdding(false);
      setHost("");
      setCode("");
      reload();
    } catch (e) {
      setMsg(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const remove = async (id: string, name: string) => {
    const ok = await ask(`Unpair ${name}? Its settings and pairing key are removed from this Mac. Your other PCs aren't changed.`, {
      title: "Remove this PC?",
      kind: "warning",
      okLabel: "Remove",
      cancelLabel: "Keep",
    });
    if (!ok) return;
    api.removeExtraPc(id).then(() => { setMsg(`${name} removed.`); reload(); }).catch((e) => setMsg(errText(e)));
  };
  return (
    <Card title="Other PCs" kicker="MORE PCS" icon="monitor">
      {extras.length > 0 && (
        <ul className="plain-list">
          {extras.map((p) => {
            const name = p.name || p.host;
            return (
              <li key={p.id}>
                <Icon name="monitor" size={16} />
                <strong>{name}</strong> <span className="muted small mono">{p.host}</span>{" "}
                {!p.enabled && <span className="muted small">· switched off</span>}{" "}
                <button
                  className="btn small ghost"
                  onClick={() => api.setExtraPcEnabled(p.id, !p.enabled).then(reload).catch((e) => setMsg(errText(e)))}
                >
                  {p.enabled ? "Disable" : "Enable"}
                </button>{" "}
                <button className="btn small ghost danger" onClick={() => remove(p.id, name)}>Remove</button>
              </li>
            );
          })}
        </ul>
      )}
      {!adding ? (
        <button className="btn" onClick={() => { setAdding(true); setMsg(""); }}>Add another PC</button>
      ) : (
        <div className="stack-switches">
          <p className="muted small">On the other PC, open PC Bridge until it shows a 6-digit pairing code, then type it here.</p>
          <label className="field">
            <span>PC</span>
            <input list="pb-other-pcs" placeholder="PC name from Tailscale, e.g. studio-pc" value={host} onChange={(e) => setHost(e.target.value)} />
            <datalist id="pb-other-pcs">
              {peers.filter((h) => h.toLowerCase() !== cfg.pc_host.toLowerCase()).map((h) => <option key={h} value={h} />)}
            </datalist>
          </label>
          <label className="field">
            <span>6-digit code</span>
            <input className="code-input" inputMode="numeric" placeholder="123456" value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, "").slice(0, 6))} />
          </label>
          <div className="row">
            <button className="btn primary" disabled={!!problem || busy} title={problem || undefined} onClick={add}>Pair</button>
            <button className="btn ghost" onClick={() => setAdding(false)}>Cancel</button>
          </div>
        </div>
      )}
      <p className="muted small">
        Each job goes to the PC with the shortest queue (and enough free graphics memory for GPU jobs); when they're equally free, your main PC. Shared folders aren't copied to other PCs: a job sends the files it needs first.
      </p>
      <p className="muted small">A friend's PC works the same way. It only runs jobs you send, and they can unpair your Mac from their PC Bridge at any time.</p>
      {msg && <p className="muted small" role="status">{msg}</p>}
    </Card>
  );
}

function MacSettings({ onRerunSetup }: { onRerunSetup: () => void }) {
  const [cfg, setCfg] = useState<BridgeConfig | null>(null);
  const [msg, setMsg] = useState("");
  useEffect(() => {
    api.getConfig().then(setCfg);
  }, []);
  if (!cfg) return null;
  const save = async (c: BridgeConfig) => {
    setCfg(c);
    await api.saveConfig(c);
    setMsg("Saved");
    setTimeout(() => setMsg(""), 1200);
  };
  return (
    <div className="stack">
      <LookCard />
      <Card title="Redirecting" kicker="ROUTING" icon="link" primary>
        <div className="stack-switches">
          <Toggle checked={cfg.redirect_enabled} onChange={(v) => { api.setRedirect(v); setCfg({ ...cfg, redirect_enabled: v }); }} label="Send heavy jobs to the PC" />
          <Toggle checked={cfg.notify_on_fallback} onChange={(v) => save({ ...cfg, notify_on_fallback: v })} label="Notify me when a job had to run on the Mac instead" />
          <Toggle checked={cfg.notify_on_finish} onChange={(v) => save({ ...cfg, notify_on_finish: v })} label="Notify me when a PC job that took a minute or more finishes" />
          <Toggle checked={cfg.gpu_warnings !== false} onChange={(v) => save({ ...cfg, gpu_warnings: v })} label="Warn me when the PC's graphics card runs too hot or out of memory during a job" />
          {cfg.gpu_warnings !== false && (
            <label className="field">
              <span>Too hot from</span>
              <select value={cfg.gpu_warn_temp_c ?? 85} onChange={(e) => save({ ...cfg, gpu_warn_temp_c: Number(e.target.value) })}>
                {[80, 85, 90].map((t) => (
                  <option key={t} value={t}>{t} °C</option>
                ))}
                {![80, 85, 90].includes(cfg.gpu_warn_temp_c ?? 85) && <option value={cfg.gpu_warn_temp_c}>{cfg.gpu_warn_temp_c} °C</option>}
              </select>
            </label>
          )}
          {cfg.gpu_warnings !== false && (
            <p className="muted small">Or graphics memory 95% full. Only when it lasts 20 seconds or more, once per job.</p>
          )}
        </div>
      </Card>
      <Card title={cfg.extra_pcs?.length ? "Main PC" : "Paired PC"} kicker="DEVICE" icon="monitor" actions={cfg.pc_host ? <Pill tone="teal" icon="check">Paired</Pill> : <Pill tone="rose">Not paired</Pill>}>
        <dl className="kv">
          <dt>Name</dt><dd>{cfg.pc_hostname || cfg.pc_host || "Not paired"}</dd>
          {cfg.pc_host && (<><dt>Address</dt><dd className="mono">{cfg.pc_host}</dd></>)}
          <dt>PC folder</dt><dd className="mono">{cfg.pc_root}</dd>
          <QuickChecksRow />
          <PcSleepRows />
        </dl>
        <div className="row">
          <button className="btn" onClick={onRerunSetup}><Icon name="refresh" size={14} /> Run setup again</button>
          <button className="btn ghost" onClick={async () => { await api.unpair(); setMsg("Unpaired. Run setup again to pair."); }}>Unpair</button>
        </div>
      </Card>
      {cfg.pc_host && <OtherPcsCard cfg={cfg} reload={() => api.getConfig().then(setCfg)} />}
      <PcStorageCard />
      <PcModelsCard />
      <Card title="Shared folders" kicker="SYNC" icon="folder">
        <ul className="folder-list">
          {cfg.shared_folders.map((f) => (
            <li key={f.mac_path}>
              <Icon name="folder" size={18} />
              <div className="folder-info">
                <div>{f.mac_path}</div>
                <div className="muted small">PC · workspace\{f.name}</div>
              </div>
              <button className="btn small ghost" onClick={() => openPath(f.mac_path)}>Open</button>
            </li>
          ))}
        </ul>
        <p className="muted small">To change folders, use “Run setup again” → Choose folders.</p>
      </Card>
      <Card title="Docker & npm/pnpm (per project)" kicker=".PCBRIDGE" icon="terminal">
        <p>Big JavaScript builds and Docker only go to the PC in projects you opt in. Put a file named <code>.pcbridge</code> in the project folder (the folder must be shared) containing:</p>
        <CopyBox command={'offload = ["npm", "pnpm", "docker"]'} explain="Remove any you don't want. Light commands like “npm install” still run on the Mac; builds and test suites go to the PC." />
        <p className="muted small">You can also send any single command from Terminal:</p>
        <CopyBox command={"pc-bridge run -- npm run build"} explain="“Run this on the PC”: works for any command inside a shared folder. (The helper commands must be installed: Run setup again → Connect to Claude.)" />
      </Card>
      <FinderActionsCard />
      <Card title="Claude connection" kicker="MCP" icon="spark">
        <div className="row">
          <button className="btn" onClick={() => api.claudeInstall(true, true).then((r) => setMsg(r.join(" · "))).catch((e) => setMsg(errText(e)))}>Reconnect to Claude</button>
          <button className="btn ghost" onClick={() => api.claudeUninstall().then(() => setMsg("Removed PC Bridge from Claude, CLAUDE.md and your PATH."))}>Disconnect from Claude</button>
        </div>
      </Card>
      <UpdatesCard />
      <AboutCard />
      {msg && <p className="toast">{msg}</p>}
    </div>
  );
}

function WinSettings({ onRerunSetup }: { onRerunSetup: () => void }) {
  const [ws, setWs] = useState<WinState | null>(null);
  const [auto, setAuto] = useState(true);
  const [helper, setHelper] = useState("");
  useEffect(() => {
    api.winGetState().then(setWs);
  }, []);
  if (!ws) return null;
  return (
    <div className="stack">
      <LookCard />
      <Card title="Startup" kicker="WINDOWS" icon="power" primary>
        <Toggle checked={auto} onChange={(v) => { setAuto(v); api.winSetAutostart(v); }} label="Start PC Bridge with Windows" />
      </Card>
      <Card title="Files" kicker="STORAGE" icon="folder">
        <p>Everything PC Bridge writes is inside <strong className="mono">{ws.root}</strong>.</p>
        <div className="row">
          <button className="btn" onClick={() => openPath(ws.root)}><Icon name="folder" size={14} /> Open folder</button>
          <button className="btn ghost" onClick={() => openPath(`${ws.root}\\logs`)}>Open logs</button>
        </div>
        <p className="muted small">Job folders older than 14 days are deleted automatically (change “cleanup_days” in {ws.root}\config\settings.json).</p>
      </Card>
      <UpdatesCard />
      <AboutCard />
      <ProgramsCard />
      <Card title="Helper" kicker="AGENT" icon="pulse">
        <p>The helper is the background program your Mac talks to. Restart it if something you just installed (like FFmpeg) still shows as missing.</p>
        <button
          className="btn"
          disabled={helper === "Restarting…"}
          onClick={async () => {
            setHelper("Restarting…");
            try {
              const r = await api.winRestartHelper();
              setHelper(`Helper running (version ${r.version})`);
            } catch (e) {
              setHelper(errText(e));
            }
          }}
        >
          Restart the helper
        </button>
        {helper && <p className="muted small">{helper}</p>}
        <QuickChecksToggle />
        <IdleSleepToggle />
      </Card>
      <Card title="Pairing" kicker="TRUST" icon="lock">
        <PairedMacs />
        <button className="btn" onClick={onRerunSetup}>Show a pairing code / run setup again</button>
      </Card>
    </div>
  );
}

function PairedMacs() {
  const [list, setList] = useState<{ index: number; name: string; paired_at: number }[] | null>(null);
  const [msg, setMsg] = useState("");
  const load = () =>
    api
      .winPairedMacs()
      .then((r) => setList(r.devices))
      .catch((e) => setMsg(errText(e)));
  useEffect(() => {
    load();
  }, []);
  if (!list) return msg ? <p className="muted small">{msg}</p> : null;
  return (
    <div className="paired-macs">
      {list.length === 0 ? (
        <p className="muted">No Mac is paired with this PC.</p>
      ) : (
        <ul className="plain-list">
          {list.map((d) => (
            <li key={d.index}>
              <Icon name="laptop" size={16} />
              <strong>{d.name}</strong>{" "}
              <span className="muted small">paired {new Date(d.paired_at * 1000).toLocaleDateString()}</span>{" "}
              <button
                className="btn small ghost danger"
                onClick={() =>
                  api
                    .winRemoveMac(d.index)
                    .then(() => {
                      setMsg(`${d.name} removed. Its key no longer works on this PC.`);
                      load();
                    })
                    .catch((e) => setMsg(errText(e)))
                }
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
      )}
      {msg && <p className="muted small">{msg}</p>}
    </div>
  );
}

export function Settings({ platform, onRerunSetup }: { platform: Platform; onRerunSetup: () => void }) {
  return platform === "windows" ? <WinSettings onRerunSetup={onRerunSetup} /> : <MacSettings onRerunSetup={onRerunSetup} />;
}
