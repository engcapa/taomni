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
const qaBlock = source.match(/#ifdef TAO_QA_MEDIA_SOURCE([\s\S]+?)#endif/);
assert.ok(qaBlock);
const qaBody = qaBlock[1].match(/if \(bit_ == kScreen\)[\s\S]*?"functionDeclaration", R"JS\(([\s\S]+?)\)JS"/);
assert.ok(qaBody);
const selectTestScreen = new Script("(" + qaBody[1] + ")");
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
  get label() { return this.nativeLabel; }
  get readyState() { return this.state; }
  getSettings() { return this.settings; }

  stop() {
    ++this.stops;
    this.state = "ended";
  }
}

function stop(kind, tracks, actualOrigin = origin, selector = select) {
  const action = selector.runInNewContext({ MediaStreamTrack: Track, location: { origin: actualOrigin } });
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

test("only the media QA build can select the synthetic desktop without displaySurface", () => {
  const synthetic = { deviceId: "screen-id", width: 800, height: 450 };
  const track = (changes = {}, label = "Screen", kind = "video", state = "live") =>
    Object.assign(new Track(kind, { ...synthetic, ...changes }, state), { nativeLabel: label });
  const desktop = track();
  stop("display", [desktop]);
  assert.equal(desktop.stops, 0);
  const qa = (tracks, actualOrigin = origin, kind = "display") =>
    stop(kind, tracks, actualOrigin, selectTestScreen);
  qa([desktop], "https://replacement.example.org");
  qa(Array(513).fill(desktop));
  qa([desktop], origin, "video");
  assert.equal(desktop.stops, 0);
  const camera = track({}, "fake_device_0");
  Object.defineProperty(camera, "label", { value: "Screen" });
  const unrelated = [
    camera, track({ groupId: "camera" }), track({ groupId: "" }), track({ deviceId: "" }),
    track({ width: 0 }), track({ height: 0 }), track({}, "Canvas"), track({}, "Screen clone"),
    track({}, "Screen", "audio"), track({}, "Screen", "video", "ended"),
    ...["window", "browser", "unknown", "", null, undefined].map(displaySurface => track({ displaySurface })),
  ];
  const targets = [desktop, track({}, "screen"), track({ displaySurface: "monitor" })];
  assert.equal(qa([...targets, ...unrelated]), undefined);
  assert.deepEqual(targets.map(t => t.stops), [1, 1, 1]);
  assert.ok(unrelated.every(t => t.stops === 0));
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
