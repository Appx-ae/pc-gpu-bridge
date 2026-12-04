// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/**
 * AI models on the PC: Ollama's models and ComfyUI's model files (PC helper 0.1.14+; older
 * helpers answer `{supported: false}` and the card stays hidden).
 */
import { size } from "./disk";

export interface OllamaModel {
  name: string;
  size: number;
  modified: number | null;
  loaded: boolean;
}

export interface ComfyFile {
  /** Exact path inside ComfyUI's models folder, e.g. "loras/style.safetensors". */
  path: string;
  folder: string;
  size: number;
  modified: number;
}

export interface ModelsReport {
  ollama: { running: boolean; models: OllamaModel[] };
  comfy: { dir: string; files: ComfyFile[] } | null;
  /** Ollama downloads still going on the PC. */
  pulls: { id: string; name: string; state: string }[];
}

/** The helper's answer, or null when it can't list models (older helper, bad answer). */
export function readModels(r: any): ModelsReport | null {
  if (!r || r.supported === false || !r.ollama || !Array.isArray(r.ollama.models)) return null;
  const comfy = r.comfy && Array.isArray(r.comfy.files) ? r.comfy : null;
  return { ollama: r.ollama, comfy, pulls: Array.isArray(r.pulls) ? r.pulls : [] };
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const total = (items: { size: number }[]) => items.reduce((a, m) => a + (m.size || 0), 0);

/** "Ollama · 4 models · 31 GB" */
export function ollamaLine(models: OllamaModel[]): string {
  return `Ollama · ${plural(models.length, "model", "models")} · ${size(total(models))}`;
}

/** "ComfyUI · 12 files · 48 GB" */
export function comfyLine(files: ComfyFile[]): string {
  return `ComfyUI · ${plural(files.length, "file", "files")} · ${size(total(files))}`;
}

/** Biggest first (a copy; the input isn't changed). */
export function bySize<T extends { size: number }>(items: T[]): T[] {
  return [...items].sort((a, b) => (b.size || 0) - (a.size || 0));
}

/** The same rule as the PC helper: "llama3.2:3b", "hf.co/user/repo:Q4_K_M". */
export function validModelName(name: string): boolean {
  const n = name.trim();
  return /^[A-Za-z0-9][A-Za-z0-9._\-/:@]{0,199}$/.test(n) && !n.includes("..");
}

/** The file name without its folder: "loras/style/ink.safetensors" -> "ink.safetensors". */
export function fileName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** The delete confirmation, naming exactly what goes and how big it is. */
export function deleteConfirmText(what: string, bytes: number, kind: "ollama" | "comfy"): string {
  const where = kind === "ollama" ? "Ollama on the PC" : "ComfyUI's models folder on the PC";
  return [
    `Delete “${what}” (${size(bytes)}) from ${where}?`,
    "",
    kind === "ollama"
      ? "To use it again, it has to be downloaded again."
      : "Workflows that use this file won't run until you put it back.",
    "This can't be undone.",
  ].join("\n");
}
