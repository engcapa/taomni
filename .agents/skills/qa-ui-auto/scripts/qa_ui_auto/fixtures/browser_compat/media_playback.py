"""Playback and camera/microphone recording through the installed CEF surface."""
from __future__ import annotations

import asyncio
import hashlib
import json
import os
import time
from pathlib import Path

from . import profile_trust, recovery
from .desktop import painted
from .desktop_input import Input
from .media_clip import VIDEO, clip_route, webm
from .monitor import LINUX, sample, until
from .package import check


PLAYBACK = ("vp8", "vp9", "camera", "microphone")
RECORDING = ("denied", "recording", "replayed", "renewed", "camera-revoked", "both-revoked")
DECODE = {"presented": (3, 10000), "frames": (3, 10000),
          "audioBytes": (1, 100_000_000), "videoBytes": (1, 100_000_000)}
PLAY = {**DECODE, "frequency": (1176, 1224), "drift": (0, 35), "volumeEvents": (2, 2),
        "redMargin": (130, 255), "blueMargin": (130, 255), "pausedMs": (450, 1950),
        "seekMs": (2350, 2550), "endedMs": (3950, 4150)}
REPLAY = {**DECODE, "recordedBytes": (1024, 64 * 1024 * 1024), "elapsedMs": (1000, 40000)}


def plan(number):
    check(number in (17, 18), "Unexpected media comparison")
    if number == 17:
        phases = ("!play-vp8", "vp8", "!play-vp9", "vp9",
                  "!probe-camera", "camera", "!probe-microphone", "microphone")
    else:
        phases = ("!request-denial", "denied", "!request-recording", "recording", "!stop-replay", "replayed",
                  "!request-fresh", "renewed", "camera-revoked", "both-revoked")
    return ("media-ready", *phases, "before-close", "closed", "receipts", "stopped")


def validate(event, data):
    check(isinstance(data, dict), "Missing media measurements")
    if event in VIDEO or event == "replayed":
        limits = REPLAY if event == "replayed" else PLAY
        check(data.keys() == limits.keys() and all(type(data[k]) is int and lo <= data[k] <= hi
              for k, (lo, hi) in limits.items()), "Missing or inconsistent playback, decoder or timeline evidence")
    elif event in ("camera", "microphone"):
        check(data.keys() == {"present", "blocked", "reason"} and type(data["present"]) is bool and
              type(data["blocked"]) is bool and data["reason"] in ("NotAllowedError", "NotFoundError"),
              "Unexpected device failure or invalid device evidence")
    elif event in ("recording", "renewed"):
        check(data.keys() == {"chunks", "synthetic"} and data["synthetic"] is True
              and type(data["chunks"]) is int and 2 <= data["chunks"] < 500,
              "The recording did not start on both controlled sources")
    else:
        check(event in ("denied", "camera-revoked", "both-revoked") and not data,
              "Unexpected media event or data")


def probe_outcome(data, prompted):
    if data["reason"] == "NotFoundError":
        check(not data["present"] and not prompted, "Missing device contradicted the hardware or prompt evidence")
        reason = "no-input-device"
    elif prompted:
        check(data["reason"] == "NotAllowedError", "Denying capture returned an unexpected error")
        reason = "explicit-site-refusal"
    else:
        check(data["reason"] == "NotAllowedError" and data["blocked"],
              "Unexplained capture denial without a prompt or pre-existing permission denial")
        reason = "permission-already-denied"
    # The ordinary desktop never authorizes acquisition. Missing hardware
    # does not exempt any of the dedicated Chromium-source assertions.
    return {"ordinary": True, "result": reason, "prompt": prompted, "deviceEnumerated": data["present"],
            "physicalCapture": {"status": "ignored", "reason": reason}, "liveTracks": 0}


FIELD = """
const nodes = document.querySelectorAll("[data-testid=bv2-workbench] section[data-document-sequence]:not([hidden]) canvas");
if (nodes.length !== 1) return null;
const canvas = nodes[0];
const {width, height} = canvas;
if (!width || !height || width * height > 16777216) return null;
const pixels = canvas.getContext("2d").getImageData(0, 0, width, height).data;
let red = 0, blue = 0;
for (let y = 0; y < height; y += 8) for (let x = 0; x < width; x += 8) {
  const offset = (y * width + x) * 4;
  const r = pixels[offset], g = pixels[offset+1], b = pixels[offset+2];
  if (r > 180 && g < 70 && b < 70) red++;
  if (b > 180 && g < 70 && r < 70) blue++;
}
return {red, blue, frame: Number(canvas.dataset.frame || 0)};
"""


def presented(field, previous, sample):
    if not sample or sample["frame"] <= previous:
        return False
    other = "blue" if field == "red" else "red"
    return sample[field] >= 120 and sample[other] < 20


class Media:
    def __init__(self, case):
        self.synthetic = case.number == 18
        self.events = RECORDING if self.synthetic else PLAYBACK
        self.received = {}
        self.lab = case.lab
        self.hashes = {}
        self.prompts = {}
        self.pending = None
        self.measured = {}
        self.last_frame = 0
        self.failure = None
        self.lab.extensions.update({"media": self.document, "media-event": self.record})
        if not self.synthetic:
            self.lab.extensions["media-field"] = self.field
            for codec in VIDEO:
                payload = webm(codec)
                self.hashes[codec] = hashlib.sha256(payload).hexdigest()
                self.lab.extensions["clip-" + codec] = clip_route(payload)

    async def field(self, request, route):
        # Hold the generated field on screen while the native driver samples
        # the installed renderer canvas. Do not send pixels over the wire.
        from aiohttp import web
        check(not self.synthetic and request.method == "POST" and request.secure and route == "direct"
              and not request.query_string and request.headers.get("Origin") == self.lab.access.origin()
              and 0 < (request.content_length or 0) <= 12 and self.pending is None,
              "Unexpected image checkpoint request")
        value = (await request.read()).decode("ascii")
        expected = ("vp8-red", "vp8-blue", "vp9-red", "vp9-blue")
        check(len(self.measured) < len(expected) and value == expected[len(self.measured)]
              and value.startswith(self.events[len(self.received)] + "-"), "Replayed or out-of-order video field")
        ready = asyncio.Event()
        self.pending = value, ready
        try:
            await asyncio.wait_for(ready.wait(), timeout=12)
        finally:
            self.pending = None
        return web.Response(status=204)

    def confirm_frames(self, ctx, codec):
        for field in ("red", "blue"):
            expected = codec + "-" + field
            def seen():
                self.healthy()
                if not self.pending or self.pending[0] != expected:
                    return None
                sample = ctx.session.execute(FIELD)
                if presented(field, self.last_frame, sample):
                    return sample, self.pending[1]
            sample, ready = until(seen, f"Missing decoded {expected} pixels on the native browser surface", 14)
            self.last_frame = sample["frame"]
            self.measured[expected] = sample
            self.lab.loop.call_soon_threadsafe(ready.set)
        return {key: value for key, value in self.measured.items() if key.startswith(codec + "-")}

    async def document(self, request, route):
        from aiohttp import web
        check(request.method == "GET" and request.secure and route == "direct" and not request.query_string,
              "Unexpected media document origin or route")
        text = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
        return web.Response(text=text.replace("$SYNTHETIC", json.dumps(self.synthetic)), content_type="text/html",
                            headers={"Cache-Control": "no-store", "Content-Security-Policy":
                                     "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; "
                                     "media-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'"})

    async def record(self, request, route):
        from aiohttp import web
        check(request.method == "POST" and request.secure and route == "direct" and not request.query_string
              and request.headers.get("Origin") == self.lab.access.origin()
              and request.content_type == "application/json" and 0 < (request.content_length or 0) <= 512,
              "An unknown origin or unbounded payload attempted to report media")
        data = json.loads(await request.read())
        if isinstance(data, dict) and data.keys() == {"event", "step"} and data["event"] == "failed":
            check(data["step"] in ("start", "playback", "pause", "seek", "resume", "probe", "request",
                                   "record", "replay", "revoke") and self.failure is None,
                  "Invalid media failure signal")
            self.failure = data["step"]
            return web.Response(status=204)
        check(isinstance(data, dict) and len(self.received) < len(self.events)
              and data.get("event") == self.events[len(self.received)], "Repeated or out-of-order media result")
        event = data.pop("event")
        validate(event, data)
        self.received[event] = data
        return web.Response(status=204)

    def healthy(self):
        self.lab.healthy()
        check(not self.failure and not self.lab.seen("media", "failed"),
              "A media control, device or decoder failed during " + (self.failure or "startup"))
        check(all(row["tls"] and row["route"] == "direct" for row in self.lab.rows),
              "The media fixture left its controlled direct HTTPS route")

    def wait(self, event):
        def available():
            self.healthy()
            return event in self.received
        until(available, f"Missing media event {event}", 45)
        return self.received[event]


def prepare(case):
    from .lab import Lab
    check(case.number in (17, 18) and not case.package.record["dock"]
          and case.package.record["mediaSource"] is (case.number == 18),
          "The selected browser package does not match this media test")
    Lab(case, secure=True, paths=("media",))
    profile_trust.follow(case)
    Input(case)
    case.media = Media(case)
    case.record("media-scope", {"source": "chromium-test-devices" if case.number == 18 else "ordinary",
                                "clipSha256": case.media.hashes, "retainedRecording": False})


def device_prompt(case, ctx):
    """Only dismiss the verified current site's deny-focused native question."""
    case.media.healthy()
    return ctx.session.execute("""
        const prompt = document.querySelector('[data-testid=bv2-media-prompt]');
        if (!prompt || !prompt.getClientRects().length) return null;
        const deny = prompt.querySelector('[data-testid=bv2-media-deny]');
        if (!deny || document.activeElement !== deny) return null;
        return {device: prompt.querySelector("h2")?.textContent,
                origins: Array.from(prompt.querySelectorAll("bdi"), el => el.textContent)};
    """)


def click(case, ctx, phase):
    media = case.media
    media.healthy()
    window = case.input.page(ctx, x=92, y=68)
    if phase.startswith("probe-"):
        device = phase.removeprefix("probe-")
        check(not media.synthetic and device in ("camera", "microphone") and device not in media.prompts,
              "Unexpected acquisition request")
        def response():
            question = device_prompt(case, ctx)
            if question:
                check(question == {"device": device.title(), "origins": [case.lab.access.origin()]},
                      "The device permission prompt is for another resource")
                return "prompt"
            return "rejected" if device in media.received else None
        prompted = until(response, "The real-device request did not resolve or ask for permission", 16) == "prompt"
        if prompted:
            check(response() == "prompt", "Device prompt changed before rejection")
            case.input.key(window, "Escape")
        media.prompts[device] = prompted
        return {"gesture": "native", "ask": prompted, "allowed": False}
    return {"gesture": "native", "action": phase}


def indicators(ctx, expected):
    # A page can observe end-of-track before Chromium closes the source.
    # Wait for native retirement independently. Never accept "stopping" or
    # an empty crashed workbench as a completed device revocation.
    def matches():
        state = ctx.session.execute("""
            const e = document.querySelector('[data-testid=bv2-surface] canvas');
            if (!e?.dataset.frame || !e.getClientRects().length) return null;
            return [...document.querySelectorAll('[data-testid=bv2-media-indicator]')]
              .map(n => [n.dataset.device,n.dataset.phase]);
        """)
        return state is not None and len(state) == len(expected) and dict(state) == expected
    until(matches, "Native capture indicators disagreed with the live media tracks", 6)


def verify_delayed_metrics(case, ctx):
    # Chromium collects Dawn information two minutes after startup. Keep the
    # original document open with both tracks stopped, then reacquire in the
    # next step. A replacement browser or recovered tab is not a pass.
    media = case.media
    deadline = media.ready_at + 130
    while (remaining := deadline - time.monotonic()) > 0:
        media.healthy()
        time.sleep(min(remaining, 1))
    current = sample(case.package)
    check(current.host == case.active.host and current.roots == case.active.roots
          and current.executions == case.active.executions,
          "A long-lived media document lost its original installed engine")
    page = painted(case, ctx, "media")
    check((page["mount"], page["document"]) == media.origin_page,
          "A long-lived media document was remounted or reloaded")
    indicators(ctx, {})
    return {"ageSeconds": int(time.monotonic() - media.ready_at), "process": current.proof()}


def observe(case, ctx, phase):
    media = case.media
    fields = media.confirm_frames(ctx, phase) if phase in VIDEO else None
    data = media.wait(phase)
    check(not os.path.lexists(case.package.home / "data/site-denials-v1.json")
          and recovery.state_files(case.package) == case.files,
          "A one-use media decision modified persistent permissions or identity")
    if phase in ("camera", "microphone"):
        return probe_outcome(data, media.prompts[phase])
    if phase in VIDEO:
        count = case.lab.count("clip-" + phase, "direct")
        check(1 <= count <= 20, "Missing or excessive requests for the WebM test pattern")
        return dict(data, codec=phase, audio="opus", resources=count, sha256=media.hashes[phase], canvas=fields)
    if phase in ("recording", "renewed"):
        current = sample(case.package)
        check(current.host == case.active.host and current.roots == case.active.roots,
              "Live recording lost its original process or identity")
        case.active = current
        return dict(data, process=current.proof(), liveTracks=2)
    if phase in ("replayed", "both-revoked", "camera-revoked"):
        indicators(ctx, {"microphone": "active"} if phase == "camera-revoked" else {})
    if phase == "replayed":
        result = dict(data, recordingRetained=False, tracksEnded=2, blobReleased=True)
        if LINUX:
            result["delayedMetrics"] = verify_delayed_metrics(case, ctx)
        return result
    return {"event": phase, "liveTracks": int(phase == "camera-revoked")}


def run(case, ctx, phase):
    if phase == "media-ready":
        page = painted(case, ctx, "media")
        case.media.last_frame = page["frame"]
        case.media.ready_at = time.monotonic()
        case.media.origin_page = (page["mount"], page["document"])
        case.media.healthy()
        check(not case.media.received and not case.media.prompts and not any(
            case.lab.count("clip-" + key) for key in VIDEO), "Media was acquired before a trusted gesture")
        return {"page": page, **recovery.capture(case, ctx)}
    if "!" + phase in case.plan:
        return click(case, ctx, phase)
    if phase in case.media.events:
        return observe(case, ctx, phase)
    case.media.healthy()
    check(tuple(case.media.received) == case.media.events, "Missing a required media or permission observation")
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx)
    check(phase == "stopped", "Unknown media shutdown step")
    return recovery.stopped(case)
