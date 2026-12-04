// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import { describe, expect, it } from "vitest";
import { previewKind, previewOutput } from "./thumbs";

describe("previewKind", () => {
  it("knows images and videos by extension, in any case", () => {
    expect(previewKind("/v/a.MP4")).toBe("video");
    expect(previewKind("/v/a (2x).png")).toBe("image");
    expect(previewKind("/v/talk (transcript).txt")).toBeNull();
    expect(previewKind("/v/.mp4")).toBeNull();
    expect(previewKind("/v.d/noext")).toBeNull();
  });
});

describe("previewOutput", () => {
  it("picks the first image or video output", () => {
    expect(previewOutput(["/v/log.txt", "/v/out.mov", "/v/b.png"])).toEqual({ path: "/v/out.mov", kind: "video" });
    expect(previewOutput(["/v/log.txt"])).toBeNull();
    expect(previewOutput(undefined)).toBeNull();
  });
});
