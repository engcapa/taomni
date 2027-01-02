// Run the compiled-in selection function against WebIDL-like tracks. The
// actual hardware close receipt is exercised by signed native TC-018.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { Script } from "node:vm";

const { test } = process.env.VITEST
  ? await import("vitest")
  : createRequire(import.meta.url)("node:test");

const source = readFileSync(resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../../../src-tauri/plugins/tao-browser/native/stop_capture.cc",
), "utf8");
const body = source.match(/"functionDeclaration", R"JS\(([\s\S]+?)\)JS"/);
assert.ok(body);
const select = new Script("(" + body[1] + ")");
const origin = "https://studio.example.org";
const device = { deviceId: "camera", groupId: "pair" };

class Track {
  constructor(type, settings, state = "live") {
    this.type = type;
    this.settings = settings;
    this.state = state;
    this.stops = 0;
  }

  get kind() { return this.type; }
  get readyState() { return this.state; }
  getSettings() { return this.settings; }

  stop() {
    ++this.stops;
    this.state = "ended";
  }
}

function stop(kind, tracks, actualOrigin = origin) {
  const action = select.runInNewContext({ MediaStreamTrack: Track, location: { origin: actualOrigin } });
  return action.call(tracks, kind, origin);
}

test("a device stop includes its live clones and preserves the other input and recorder sources", () => {
  for (const kind of ["audio", "video"]) {
    const other = kind === "audio" ? "video" : "audio";
    const tracks = [
      new Track(kind, device), new Track(kind, device),
      new Track(other, device), new Track(kind, device, "ended"),
      new Track(kind, { deviceId: "canvas" }), new Track(kind, {}),
      new Track("video", { ...device, displaySurface: "window" }),
    ];
    assert.equal(stop(kind, tracks), undefined);
    assert.deepEqual(tracks.map(t => t.stops), [1, 1, 0, 0, 0, 0, 0]);
  }
});

test("a display stop leaves the camera and microphone untouched", () => {
  const tracks = [
    new Track("video", { displaySurface: "monitor" }),
    new Track("video", device),
    new Track("audio", device),
  ];
  stop("display", tracks);
  assert.deepEqual(tracks.map(t => t.stops), [1, 0, 0]);
});

test("a stale origin or an oversized target array cannot select a track", () => {
  const track = new Track("video", device);
  stop("video", [track], "https://replacement.example.org");
  stop("video", Array(513).fill(track));
  assert.equal(track.stops, 0);
});

test("shadowing a track's properties cannot redirect the stopped device", () => {
  const mic = new Track("audio", device);
  Object.defineProperty(mic, "kind", { value: "video" });
  mic.stop = () => { throw Error("untrusted shadow method"); };
  stop("video", [mic]);
  assert.equal(mic.stops, 0);
  stop("audio", [mic]);
  assert.equal(mic.stops, 1);
});
