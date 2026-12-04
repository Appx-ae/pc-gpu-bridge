// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
/** Which job output gets a preview on the Jobs page. Pure, so it is tested. */

const VIDEO = ["mp4", "mov", "m4v", "mkv", "avi", "webm", "mts", "m2ts", "mpg", "mpeg", "wmv", "flv", "3gp", "ts"];
const IMAGE = ["jpg", "jpeg", "png", "tif", "tiff", "bmp", "webp", "gif", "heic"];

export type PreviewKind = "image" | "video";

export function previewKind(path: string): PreviewKind | null {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return null;
  const ext = name.slice(dot + 1).toLowerCase();
  if (VIDEO.includes(ext)) return "video";
  if (IMAGE.includes(ext)) return "image";
  return null;
}

/** The first output that is an image or a video, if any (whether it still exists is checked on the Mac). */
export function previewOutput(outputs: string[] | undefined): { path: string; kind: PreviewKind } | null {
  for (const path of outputs ?? []) {
    const kind = previewKind(path);
    if (kind) return { path, kind };
  }
  return null;
}
