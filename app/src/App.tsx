// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errText, type Platform } from "./lib/api";
import { Wizard } from "./components/Wizard";
import { macSteps } from "./steps/MacSteps";
import { winSteps } from "./steps/WinSteps";
import { Status } from "./pages/Status";
import { Live } from "./pages/Live";
import { Jobs } from "./pages/Jobs";
import { Settings } from "./pages/Settings";
import { Help } from "./pages/Help";
import { Switch } from "./components/v2";
import { BridgeProvider, useBridge, useBridgeSource } from "./lib/bridge";
import { COLORS, lanes } from "./lib/live";
import { NoticesProvider } from "./lib/notices";
import { NoticeBell } from "./components/notices";

type Tab = "status" | "live" | "jobs" | "settings" | "help";
const TABS: [Tab, string][] = [
  ["status", "Status"],
  ["live", "Live activity"],
  ["jobs", "Jobs"],
  ["settings", "Settings"],
  ["help", "Help"],
];
const isTab = (t: unknown): t is Tab => TABS.some(([id]) => id === t);

function Sidebar({ tab, setTab }: { tab: Tab; setTab: (t: Tab) => void }) {
  const b = useBridge();
  const l = lanes(b.jobs, Date.now() / 1000);
  const paused = b.platform !== "windows" && !b.sending;
  const liveColor = paused ? COLORS.amber : COLORS.green;
  const counts: [string, string, number][] = [
    ["Running", COLORS.cyan, l.running.length],
    ["Queued", COLORS.violet, l.queued.length],
    ["Done today", COLORS.green, l.doneToday],
  ];
  return (
    <aside className="v2-side" aria-label="PC Bridge">
      <div className="lights-gap" data-tauri-drag-region />
      <div className="brand-row">
        <span className="brand" data-tauri-drag-region>PC Bridge</span>
        {b.platform !== "windows" && <NoticeBell />}
      </div>
      <nav aria-label="Sections" style={{ display: "contents" }}>
        {TABS.map(([id, label]) => (
          <div key={id} style={{ display: "contents" }}>
            <button className="v2-tab pb-press" aria-current={tab === id ? "page" : undefined} onClick={() => setTab(id)}>
              {label}
              {id === "live" && <span className={paused ? "dot8" : "dot8 pb-live-dot"} style={{ background: liveColor }} aria-hidden />}
            </button>
            {id === "live" && (
              <div className="v2-counts">
                {counts.map(([k, c, v]) => (
                  <span key={k}>
                    <span className="dot6" style={{ background: c }} aria-hidden />
                    <span className="k">{k}</span>
                    <span className="v">{b.loaded ? v : "–"}</span>
                  </span>
                ))}
              </div>
            )}
          </div>
        ))}
      </nav>
      {b.platform === "windows" ? (
        <div className="v2-send">
          <span>
            {b.light === "green" ? "Ready for jobs" : b.light === "yellow" ? "Tailscale is off" : "Helper not running"}
            <span className="sub">{b.pcName || "This PC"}</span>
          </span>
          <span className="dot10" style={{ background: b.light === "green" ? COLORS.green : b.light === "yellow" ? COLORS.amber : COLORS.red }} aria-hidden />
        </div>
      ) : (
        <div className="v2-send">
          <span>
            Send jobs to PC
            {b.route === "pc" && <span className="sub">Every heavy job</span>}
          </span>
          <Switch on={b.sending} label="Send jobs to PC" onChange={(v) => void api.setRoute(v ? "auto" : "mac")} />
        </div>
      )}
    </aside>
  );
}

function Shell({ platform, onRerunSetup }: { platform: Platform; onRerunSetup: () => void }) {
  const bridge = useBridgeSource(platform);
  const [tab, setTab] = useState<Tab>("status");
  // The menu bar panel's Jobs and Settings buttons open the window on that page.
  useEffect(() => {
    api.takePendingTab().then((t) => isTab(t) && setTab(t)).catch(() => {});
    const un = listen<string>("open-tab", (e) => {
      if (isTab(e.payload)) setTab(e.payload);
      void api.takePendingTab();
    });
    return () => void un.then((f) => f());
  }, []);
  const classic = tab === "settings" || tab === "help";
  return (
    <BridgeProvider value={bridge}>
      <NoticesProvider>
      <div className="v2-shell">
        <Sidebar tab={tab} setTab={setTab} />
        <div className="v2-drag" data-tauri-drag-region />
        <main className={tab === "live" ? "v2-main live" : "v2-main"}>
          {tab === "status" && <Status />}
          {tab === "live" && <Live />}
          {tab === "jobs" && <Jobs />}
          {classic && (
            <div className="classic">
              <h2 className="v2-title">{tab === "settings" ? "Settings" : "Help"}</h2>
              {tab === "settings" ? <Settings platform={platform} onRerunSetup={onRerunSetup} /> : <Help platform={platform} />}
            </div>
          )}
        </main>
      </div>
      </NoticesProvider>
    </BridgeProvider>
  );
}

interface Boot {
  platform: Platform;
  version: string;
  setupComplete: boolean;
  wizardStep: number;
}

/** Load where the user is: platform, and whether setup finished (or which step to resume). */
async function boot(): Promise<Boot> {
  const info = await api.appInfo();
  document.documentElement.dataset.platform = info.platform;
  // The Mac window is see-through with the system's blur behind it (tauri.macos.conf.json).
  if (info.platform === "macos") document.documentElement.dataset.blur = "native";
  if (info.platform === "windows") {
    const ws = await api.winGetState();
    return { platform: info.platform, version: info.version, setupComplete: ws.setup_complete, wizardStep: ws.wizard_step };
  }
  const cfg = await api.getConfig();
  return { platform: info.platform, version: info.version, setupComplete: cfg.setup_complete, wizardStep: cfg.wizard_step };
}

/** Persist wizard progress so the app resumes at the same step after closing. */
async function saveProgress(platform: Platform, step: number, complete?: boolean) {
  if (platform === "windows") {
    const ws = await api.winGetState();
    await api.winSaveState({ ...ws, wizard_step: step, setup_complete: complete ?? ws.setup_complete });
  } else {
    const cfg = await api.getConfig();
    await api.saveConfig({ ...cfg, wizard_step: step, setup_complete: complete ?? cfg.setup_complete });
  }
}

export function App() {
  const [b, setB] = useState<Boot | null>(null);
  const [err, setErr] = useState("");
  const [wizard, setWizard] = useState(false);

  useEffect(() => {
    boot()
      .then((x) => {
        setB(x);
        setWizard(!x.setupComplete);
      })
      .catch((e) => setErr(errText(e)));
  }, []);

  if (err) {
    return (
      <div className="center-screen">
        <h2>PC Bridge couldn't start</h2>
        <p className="error">{err}</p>
      </div>
    );
  }
  if (!b) return <div className="center-screen"><span className="spinner" /></div>;

  if (wizard) {
    const steps = b.platform === "windows" ? winSteps : macSteps;
    return (
      <Wizard
        platform={b.platform === "windows" ? "windows" : "macos"}
        steps={steps}
        start={b.setupComplete ? 0 : b.wizardStep}
        onStep={(i) => void saveProgress(b.platform, i)}
        onFinish={async () => {
          await saveProgress(b.platform, 0, true);
          setB({ ...b, setupComplete: true, wizardStep: 0 });
          setWizard(false);
        }}
      />
    );
  }

  return <Shell platform={b.platform} onRerunSetup={() => setWizard(true)} />;
}
