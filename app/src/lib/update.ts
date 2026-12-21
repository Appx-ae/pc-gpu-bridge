// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errText } from "./api";

/** The downloaded version that waits for a restart, or null. */
export function useUpdateReady(): string | null {
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    api.updateReady().then(setVersion).catch(() => {});
    const un = listen<string | null>("update-ready", (e) => setVersion(e.payload));
    return () => void un.then((f) => f());
  }, []);
  return version;
}

/** Restart into the waiting version. Answers what to tell when it can't happen right now. */
export async function restartToUpdate(): Promise<string> {
  try {
    return (await api.restartToUpdate()) ? "" : "The PC is still working. PC Bridge restarts and updates right after that.";
  } catch (e) {
    return errText(e);
  }
}
