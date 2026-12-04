// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * Colour style: the three soft glows behind the frosted glass of the main window, setup and the
 * menu bar panel. Chosen in Settings, remembered on this Mac, and applied to every open window.
 */

export interface Look {
  id: string;
  label: string;
  /** Three glow colours as "r, g b" triples: top left, top right, bottom. */
  glows: [string, string, string];
}

export const LOOKS: Look[] = [
  { id: "aurora", label: "Aurora", glows: ["124, 58, 237", "14, 165, 233", "16, 185, 129"] },
  { id: "sunset", label: "Sunset", glows: ["219, 39, 119", "249, 115, 22", "124, 58, 237"] },
  { id: "ocean", label: "Ocean", glows: ["37, 99, 235", "6, 182, 212", "20, 184, 166"] },
  { id: "forest", label: "Forest", glows: ["22, 163, 74", "13, 148, 136", "101, 163, 13"] },
  { id: "graphite", label: "Graphite", glows: ["120, 120, 140", "120, 120, 140", "120, 120, 140"] },
];

const KEY = "pcb-look";

export function currentLook(): Look {
  let id = "aurora";
  try {
    id = localStorage.getItem(KEY) || id;
  } catch {
    /* storage off: the default look */
  }
  return LOOKS.find((l) => l.id === id) ?? LOOKS[0];
}

/** Paint the glows of this window with `look`. */
export function applyLook(look: Look = currentLook()) {
  const s = document.documentElement.style;
  look.glows.forEach((c, i) => s.setProperty(`--glow-${"abc"[i]}`, c));
  // Graphite keeps only a faint grey haze.
  s.setProperty("--glow-strength", look.id === "graphite" ? "0.35" : "1");
  document.documentElement.dataset.look = look.id;
}

/** Remember `id` and repaint; other windows (the menu bar panel) follow through the storage event. */
export function setLook(id: string) {
  try {
    localStorage.setItem(KEY, id);
  } catch {
    /* storage off: only this window changes, until the app restarts */
  }
  applyLook(LOOKS.find((l) => l.id === id) ?? LOOKS[0]);
}

/** Apply the saved look now and whenever another window changes it. */
export function followLook() {
  applyLook();
  window.addEventListener("storage", (e) => {
    if (e.key === KEY) applyLook();
  });
}
