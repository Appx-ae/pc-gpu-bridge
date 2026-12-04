// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { bySize, comfyLine, deleteConfirmText, fileName, ollamaLine, readModels, validModelName } from "./models";

const GB = 1e9;

describe("AI models on the PC", () => {
  it("hides for older helpers and bad answers", () => {
    expect(readModels({ supported: false })).toBeNull();
    expect(readModels(null)).toBeNull();
    expect(readModels({ supported: true, ollama: {} })).toBeNull();
    const r = readModels({ supported: true, ollama: { running: false, models: [] }, comfy: null });
    expect(r).toEqual({ ollama: { running: false, models: [] }, comfy: null, pulls: [] });
  });

  it("writes the totals per kind", () => {
    const ms = [4, 9, 8, 10].map((g, i) => ({ name: `m${i}`, size: g * GB, modified: null, loaded: false }));
    expect(ollamaLine(ms)).toBe("Ollama · 4 models · 31 GB");
    expect(ollamaLine(ms.slice(0, 1))).toBe("Ollama · 1 model · 4.0 GB");
    const files = Array.from({ length: 12 }, (_, i) => ({ path: `loras/${i}`, folder: "loras", size: 4 * GB, modified: 0 }));
    expect(comfyLine(files)).toBe("ComfyUI · 12 files · 48 GB");
  });

  it("sorts by size without changing the input", () => {
    const a = [{ size: 1 }, { size: 3 }, { size: 2 }];
    expect(bySize(a).map((x) => x.size)).toEqual([3, 2, 1]);
    expect(a[0].size).toBe(1);
  });

  it("checks model names like the PC does", () => {
    for (const ok of ["llama3.2:3b", "hf.co/user/repo:Q4_K_M", " qwen2.5 "]) expect(validModelName(ok)).toBe(true);
    for (const bad of ["", "-rf", "a b", "a;b", "../x"]) expect(validModelName(bad)).toBe(false);
  });

  it("names the model and its size in the confirmation", () => {
    const t = deleteConfirmText("llama3.2:3b", 2 * GB, "ollama");
    expect(t).toContain("Delete “llama3.2:3b” (2.0 GB) from Ollama on the PC?");
    expect(t).toContain("can't be undone");
    expect(deleteConfirmText("loras/x.safetensors", 200e6, "comfy")).toContain("(200 MB) from ComfyUI's models folder");
    expect(fileName("loras/style/ink.safetensors")).toBe("ink.safetensors");
  });
});
