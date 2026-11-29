import React from "react";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

let mediaSnapshot;
let previousHost;
beforeAll(async () => {
  previousHost = globalThis.__taomniHost;
  globalThis.__taomniHost = { React };
  ({ mediaSnapshot } = await import("../frontend/mediaDiagnostics.js"));
});
afterAll(() => { globalThis.__taomniHost = previousHost; });

const range = (end) => ({ length: 1, start: () => 0, end: () => end });

describe("passive media observations", () => {
  it("does not query timeline getters before metadata is available", () => {
    const player = { readyState: 0, networkState: 2, paused: true, seeking: false, error: null };
    for (const name of ["currentTime", "duration", "seekable", "buffered"]) {
      Object.defineProperty(player, name, { get() { throw new Error("Unprerolled " + name); } });
    }
    expect(mediaSnapshot(player)).toMatchObject({
      readyState: 0, duration: null, currentTime: null,
      timelineSampled: false, seekable: null, buffered: null,
    });
  });

  it("does not let a seekable query turn an unknown duration into a cached zero", () => {
    let readyState = 1;
    let duration = Infinity;
    const player = {
      get readyState() { return readyState; },
      get duration() { return duration; },
      currentTime: 0, networkState: 2, paused: true, seeking: false, error: null,
      get seekable() {
        // WebKitGTK 2.50.4 maxTimeSeekable calls recalculateDurationIfNeeded:
        // an unknown duration becomes the current position before preroll.
        if (!Number.isFinite(duration)) duration = this.currentTime;
        return range(duration);
      },
      get buffered() { return range(duration); },
    };
    const pending = mediaSnapshot(player);
    expect(duration).toBe(Infinity);
    expect(pending).toMatchObject({ duration: null, timelineSampled: false });

    readyState = 4;
    duration = 12;
    expect(mediaSnapshot(player)).toMatchObject({
      duration: 12, currentTime: 0, timelineSampled: true,
      seekable: [[0, 12]], buffered: [[0, 12]],
    });
  });

  it("retains the actual ready timeline, dimensions and decoder error", () => {
    const player = {
      readyState: 4, networkState: 1, paused: false, seeking: false,
      currentTime: 5, duration: 12, videoWidth: 160, videoHeight: 90,
      seekable: range(12), buffered: range(7), error: { code: 3, message: "Decoder rejected" },
    };
    expect(mediaSnapshot(player)).toMatchObject({
      currentTime: 5, duration: 12, width: 160, height: 90,
      seekable: [[0, 12]], buffered: [[0, 7]],
      error: { code: 3, message: "Decoder rejected" },
    });
  });
});
