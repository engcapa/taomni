"""Two real Chromium endpoints. Receipts contain counts, never ICE, media or SDP."""
from __future__ import annotations

import json
import os
from pathlib import Path

from . import profile_trust, recovery
from .conference_relay import MeetingRelay
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .media_playback import indicators
from .monitor import sample, until
from .package import check

COUNTS = {"audio": 1, "video": 1, "decoded": 3, "samples": 2400, "sentAudio": 1, "sentVideo": 1}
EVENTS = ("peers-live", "share-declined", "share-live", "peer-ended")


def plan(number):
    check(number in (26, 27), "Unknown meeting scenario")
    return ("meeting-ready", "!join-meeting", "peers-live", "!share-request", "share-declined",
            "!share-request", "share-live", "!end-meeting", "peer-ended",
            "before-close", "closed", "receipts", "stopped")


def validate(phase, data, position):
    check(0 <= position < len(EVENTS) and phase == EVENTS[position]
          and isinstance(data, dict) and data.keys() == COUNTS.keys()
          and all(type(data[k]) is int and n <= data[k] <= 100_000_000 for k, n in COUNTS.items()),
          "Missing or invalid audio samples, decoded frames, peer bytes or call order")


def failure_step(data):
    check(data.keys() == {"step"} and data["step"] in (
        "startup", "sender", "decode", "pair", "echo", "capture", "inputs", "peers",
        "signaling", "play", "decline", "display", "restore"), "Invalid meeting failure")
    return data["step"]


def prepare(case):
    check(case.number in (26, 27) and case.package.record["mediaSource"] is True and not case.package.record["dock"],
          "A call may only run with isolated, signed Chromium test sources")
    relay = MeetingRelay() if case.number == 27 else None
    lab = Lab(case, secure=True, paths=("meeting",), service=relay)
    profile_trust.follow(case)
    Input(case)
    case.peer_counts = {}
    case.meeting_failure = None

    async def serve(request, route):
        from aiohttp import web
        check(request.method == "GET" and request.secure and not request.query and route == "direct",
              "Unexpected meeting document request")
        page = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
        if relay:
            page = page.replace('data-route="direct"', 'data-route="turn"')
        return web.Response(text=page,
                            content_type="text/html", headers={"Cache-Control": "no-store",
                            "Content-Security-Policy": "default-src 'none'; script-src 'unsafe-inline'; "
                            "style-src 'unsafe-inline'; media-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'"})

    async def counts(request, route):
        from aiohttp import web
        check(request.method == "POST" and request.secure and not request.query and route == "direct"
              and request.content_type == "application/json" and 0 < (request.content_length or 0) <= 400
              and request.headers.get("Origin") == lab.access.origin(), "Unexpected meeting receipt")
        data = json.loads(await request.read())
        check(isinstance(data, dict), "Invalid peer payload")
        phase = data.pop("phase", None)
        check(case.meeting_failure is None, "Meeting already failed")
        if phase == "failed":
            case.meeting_failure = failure_step(data)
            return web.Response(status=204)
        pair = data.pop("selectedPair", None)
        check(pair == ("turn-both" if relay else "direct-both"), "Unexpected UDP path at a call endpoint")
        validate(phase, data, len(case.peer_counts))
        evidence = {"peerDeltas": data, "selectedPair": pair}
        if relay:
            evidence["turn"] = relay.receipt()
        case.peer_counts[phase] = evidence
        return web.Response(status=204)

    lab.extensions.update({"meeting": serve, "peer-counts": counts})


def run(case, ctx, phase):
    lab = case.lab

    def healthy():
        lab.healthy()
        check(not case.meeting_failure and not lab.seen("meeting", "failed"),
              "The controlled call failed during " + (case.meeting_failure or "startup"))

    healthy()
    if phase == "meeting-ready":
        content = painted(case, ctx, "meeting")
        check(not case.peer_counts, "Media started before consent")
        return {"content": content, "testSources": True, **recovery.capture(case, ctx)}
    if "!" + phase in case.plan:
        if case.number == 27 and phase == "end-meeting":
            check(tuple(case.peer_counts) == EVENTS[:-1], "Premature TURN teardown")
            lab.perform(lab.service.finish())
        case.input.page(ctx, x=109, y=68)
        return {"nativeGesture": True}
    if phase in EVENTS:
        until(lambda: healthy() or phase in case.peer_counts, "Missing decoded peer media", 44)
        expected = {"camera": "active", "microphone": "active"}
        if phase == "share-live":
            expected = {"camera": "sharedVideo", "microphone": "active", "screen": "sharedVideo"}
        if phase == "peer-ended":
            expected = {}
        indicators(ctx, expected)
        check(not os.path.lexists(case.package.home / "data/site-denials-v1.json")
              and recovery.state_files(case.package) == case.files, "A one-use decision changed saved rules")
        tree = sample(case.package)
        check(tree.host == case.active.host and tree.roots == case.active.roots,
              "The call moved to another process or identity")
        case.active = tree
        return {**case.peer_counts[phase], "indicators": expected, "process": tree.proof()}
    check(tuple(case.peer_counts) == EVENTS, "A required call observation is missing")
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx)
    check(phase == "stopped", "Unexpected call teardown")
    result = recovery.stopped(case)
    if case.number == 27:
        result["turn"] = lab.perform(lab.service.retirement())
    return result
