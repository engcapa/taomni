"""Validate real media callbacks on Chromium test sources without retaining content."""
from __future__ import annotations

import os
import time

from . import profile_trust
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .media_playback import indicators
from .monitor import sample, until
from .package import check, obj
from .rtc_lab import Rtc

KINDS = {"mic-block": "microphone", "mic-active": "microphone", "atlas": "microphone",
         "camera": "camera", "child-camera": "camera", "display": "display",
         "private-deny": "camera", "private-ask": "camera"}
PAGES = (set(KINDS) - {"child-camera"}) | {"cross-media"}


def plan(_):
    return ("mic-block", "!request-media", "site-denied", "!request-media", "automatic-denial",
            "site-cleared", "mic-active", "!request-media", "live", "switched",
            "atlas", "!request-media", "denied", "retained", "!request-media", "denied",
            "camera", "!request-media", "live", "ended", "cross-media", "!request-media",
            "denied", "display", "!request-media", "denied", "!request-media", "live", "ended",
            "private-deny", "!request-media", "denied", "!request-media", "automatic-denial",
            "private-retired", "private-ask", "!request-media", "denied", "private-retired", "released")


def prepare(case):
    check(case.number == 5 and case.package.record.get("mediaSource") is True and not case.package.record["dock"],
          "Use a separate pinned comparison with the synthetic source and real consent UI")
    lab = Lab(case, service=Rtc(), paths=tuple(KINDS) + ("cross-media",))
    lab.service.begin("mic-block")
    lab.options = {key: {"media": kind} for key, kind in KINDS.items()}
    lab.options["display"]["syntheticDesktop"] = True
    profile_trust.follow(case)
    Input(case)
    case.case_file = case.package.home / "data" / "site-denials-v1.json"
    case.private = set()
    case.record("media-scope", dict(source="Chromium controlled device", permission="real",
                                   retainedMedia=False, gaps=["physical-device", "os-privacy-denial-and-recovery"]))


def rules(case):
    if not os.path.lexists(case.case_file):
        return []
    value = obj(case.case_file)
    check(value.keys() == {"schema", "rules"} and value["schema"] == 1, "Invalid persistent media rules")
    return [item["target"] for item in value["rules"]]


def page(case, ctx, key):
    private = key.startswith("private-")
    content = painted(case, ctx, key, tabs=2 if private else 1, surfaces=2 if private else 1)
    tree = sample(case.package, instances=1 + int(private or key == "atlas"))
    lab = case.lab
    case.top = key
    case.key = "child-camera" if key == "cross-media" else key
    lab.wait(case.key)
    check(not rules(case) and not lab.seen(case.key, "started"), "Unexpected automatic capture or media grant")
    if key == "mic-block":
        case.primary = tree
        case.first_pair = lab.service.collect("direct")
        case.sent = lab.service.pulses
    elif key == "atlas":
        check(case.primary.roots.keys() < tree.roots.keys(), "A different identity reused the original profile")
        case.atlas = tree
    elif private:
        case.temp, = [path for path, _ in tree.roots.values() if path.parent.name == "volatile"]
        check(case.temp not in case.private and case.primary.roots.keys() < tree.roots.keys(),
              "Unexpected reuse of a private device permission owner")
        case.private.add(case.temp)
    else:
        check(case.primary.roots == tree.roots, "The current identity changed during permission review")
        if key == "mic-active":
            lab.service.quiet()
    return dict(content=content, native=tree.proof(), device=KINDS[case.key])


def request(case, ctx):
    lab = case.lab
    for token in ("no-track", "capture-error"):
        check(not lab.seen(case.key, token), "A media test source was not available")
    case.started = lab.seen(case.key, "started")
    case.denied = lab.seen(case.key, "denied")
    case.stopped = lab.seen(case.key, "stopped")
    # The visible embedded document has its own physical input target.
    case.input.page(ctx, 90, 264 if case.top == "cross-media" else 235)
    return dict(gesture="foreground button", control=KINDS[case.key])


def media(case, event, expected, unexpected, key=None):
    lab = case.lab
    key = key or case.key
    def complete():
        lab.healthy()
        check(not lab.seen(key, "no-track") and not lab.seen(key, "capture-error"),
              "No matching live device track. Record a source or platform gap")
        return lab.seen(key, event) >= expected
    until(complete, "No matching device or stop notification", 30)
    time.sleep(.35)
    check(lab.seen(key, event) == expected
          and lab.seen(key, "denied" if event == "started" else "started") == unexpected,
          "Track and native permission result contradicted each other")
    return {"event": event, "device": KINDS[key], "number": expected}


def denial(case, ctx, phase):
    result = media(case, "denied", case.denied + 1, case.started)
    origin = case.lab.access.origin()
    blocked = case.key == "mic-block"
    expected = [dict(device="microphone", origin=origin, top=origin)] if blocked else []
    check(rules(case) == expected, "Wrong device rule persisted or a private decision escaped")
    if blocked:
        rtc = case.lab.service
        until(lambda: rtc.pulses >= case.sent + 3, "Denying microphone access stopped data transfer", 6)
        check(case.first_pair["digest"] == rtc.digest and rtc.channel.readyState == "open",
              "The independent data channel was replaced after a site refusal")
        result.update(messages=rtc.pulses, unchangedChannel=True)
        case.sent = rtc.pulses
    if phase == "automatic-denial":
        check(not ctx.session.execute("return !!document.querySelector('[data-testid=bv2-media-prompt]')"),
              "Repeated access re-prompted despite a retained block")
    return dict(result, persistentBlocks=len(expected))


def run(case, ctx, phase):
    if phase in PAGES:
        return page(case, ctx, phase)
    if phase == "request-media":
        return request(case, ctx)
    if phase in ("denied", "site-denied", "automatic-denial"):
        return denial(case, ctx, phase)
    if phase == "site-cleared":
        check(not rules(case), "Removing the visible rule left the site blocked on disk")
        return dict(persistentBlocks=0)
    if phase == "live":
        result = media(case, "started", case.started + 1, case.denied)
        if case.key == "display":
            indicators(ctx, {"screen": "active"})
        check(not rules(case) and case.lab.seen(case.key, "stopped") == case.stopped,
              "A permission was persisted, or the live indicator outlasted the actual track")
        return dict(result, process=sample(case.package).proof(), retainedMedia=False)
    if phase in ("switched", "ended"):
        result = media(case, "stopped", case.stopped + 1, case.started + 1)
        if case.key == "display":
            indicators(ctx, {})
        check(not rules(case), "Revocation created an enduring permission")
        return result
    if phase == "retained":
        until(lambda: not any((path / ".cef-owner").exists() for token, (path, _) in case.atlas.roots.items()
                              if token not in case.primary.roots), "The alternate microphone owner is still active", 15)
        case.top = case.key = "mic-active"
        check(sample(case.package).roots == case.primary.roots, "No retained primary profile")
        return dict(page=painted(case, ctx, case.key), stillRecording=False)
    if phase == "private-retired":
        until(lambda: not os.path.lexists(case.temp), "The private permission owner did not retire", 20)
        check(sample(case.package).roots == case.primary.roots and not rules(case), "A private site block escaped")
        return dict(removed=True, persistentBlocks=0)
    check(phase == "released" and len(case.private) == 2 and not rules(case), "Missing private comparison")
    until(lambda: case.primary.released(), "The primary device owner did not exit", 20)
    return dict(retired=True, temporaryOwners=2, syntheticSources=True, physicalDevices="unverified")
