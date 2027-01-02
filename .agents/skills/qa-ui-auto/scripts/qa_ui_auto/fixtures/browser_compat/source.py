"""Original bytes and live DOM must remain independently observable and inert."""
from __future__ import annotations

import asyncio
import time

from .desktop import painted
from .desktop_input import CTRL, SOURCE, Input
from .lab import Lab
from .monitor import sample, until
from .package import check
from .tools import no_listener

READS = (("source", "original"), ("source", "snapshot"), ("legacy", "legacy-text"),
         ("gzip", "uncompressed"), ("chunked", "joined"), ("cached", "cache-hit"),
         ("post-target", "post-once"), ("proxy-source", "through-proxy"))


def plan(_):
    result = ["loaded-source", "!source-key", "!select-text", "original", "!select-text", "snapshot"]
    for key, end in READS[2:5]:
        result += ["loaded-" + key, "!select-text", end]
    result += ["cold-cache", "separator", "loaded-cached", "!select-text", "cache-hit", "!post",
               "loaded-post-target", "!select-text", "post-once", "loaded-oversize", "limited",
               "loaded-no-store", "discarded", "loaded-moving", "!redirect", "invalidated",
               "direct-closed", "loaded-proxy-source", "!select-text", "through-proxy", "reader-closed"]
    return result


def prepare(case):
    lab = Lab(case, routes=True, paths=tuple(k for k, _ in READS) +
              ("child-source", "oversize", "no-store", "moving", "separator", "replacement"))
    lab.options["moving"] = {"redirect": True}
    async def release(request, route):
        from aiohttp import web
        await case.redirect.wait()
        return web.Response(text="continue")
    case.redirect = asyncio.Event()
    lab.extensions["hold"] = release
    Input(case)
    check(not case.input.port.clipboard(), "Source tests need the isolated empty clipboard")
    case.stack.callback(case.input.clear)


def temporary(tree):
    return {(f.name, f.stat().st_size) for path, _ in tree.roots.values()
            for f in (path / "cef/.temp").rglob("*") if not f.is_symlink() and f.is_file()}


def unchanged(case):
    lab = case.lab
    lab.healthy()
    deltas = (len(lab.rows) - case.baseline, len(lab.notifications) - case.signals,
              len(lab.proxies.connects) - case.tunnels)
    check(deltas == (0, 0, 0),
          f"Source side effects (requests, events, proxy attempts)={deltas}")


def settle_proxy(case):
    # Before even opening the menu, let Chromium finish its startup probes.
    # Only a 502 for an unrelated destination can extend this interval. Never
    # move the document or script baseline, or absorb an established tunnel.
    lab = case.lab
    stable = time.monotonic()
    def settled():
        nonlocal stable
        attempts = lab.proxies.connects[case.tunnels:]
        if attempts:
            check(all(value == "unrelated" for value in attempts),
                  "Unexpected proxy traffic before View Source")
            case.tunnels += len(attempts)
            stable = time.monotonic()
        unchanged(case)
        return time.monotonic() - stable >= 3
    until(settled, "Proxy startup was not quiet before View Source", 12)


def quiet(case):
    time.sleep(.4)
    unchanged(case)
    check(temporary(case.live) == case.scratch, "Source created a temporary file")
    check(not case.input.port.clipboard() or case.input.port.clipboard() == case.input.copied,
          "A source command copied without confirmation")
    return {"unchangedSideEffects": True, "requests": case.baseline, "events": case.signals}


def loaded(case, ctx, key):
    lab = case.lab
    if key == "cached":
        lab.wait(key, "ready", minimum=2)
        check(lab.count(key) == 1, "The second document did not hit the fresh original cache entry")
    route = "http" if key == "proxy-source" else "direct"
    page = painted(case, ctx, key, route=route)
    if key == "post-target":
        check([row["method"] for row in lab.rows if row["task"] == key] == ["POST"],
              "Expected one POST and no GET of the submitted resource")
    if key == "source":
        lab.wait("child-source")
    if key == "moving":
        until(lambda: lab.count("hold") == 1, "Delayed navigation did not start")
    case.live = sample(case.package)
    case.key = key
    case.scratch = temporary(case.live)
    case.baseline, case.signals = len(lab.rows), len(lab.notifications)
    case.tunnels = len(lab.proxies.connects)
    if key == "proxy-source":
        settle_proxy(case)
    return {"painted": page, "checked": no_listener(case.live), "initialRequests": case.baseline,
            "initialEvents": case.signals, "initialProxyAttempts": case.tunnels}


def selected(case, snapshot):
    io, lab = case.input, case.lab
    expected, absent = ("B", "A") if snapshot else ("A", "B")
    marker = lambda kind: f"SOURCE-{kind}-{case.key}-{lab.token}"
    value = io.clipboard(marker(expected))
    check(marker(absent) not in value and f"SOURCE-A-child-source-{lab.token}" not in value
          and f"SOURCE-B-child-source-{lab.token}" not in value
          and ("中文快照" if snapshot else "中文来源") in value and "<script>" in value,
          "Wrong document, encoding, frame or source representation")
    io.clear()
    return {"view": "snapshot" if snapshot else "response", "controlledSelection": True, **quiet(case)}


def run(case, ctx, phase):
    lab, io = case.lab, case.input
    if phase.startswith("loaded-"):
        return loaded(case, ctx, phase.removeprefix("loaded-"))
    if phase == "cold-cache":
        return {"initial": painted(case, ctx, "cached")}
    if phase == "separator":
        return {"other": painted(case, ctx, "separator")}
    if phase == "source-key":
        io.key(io.page(ctx, 161, 153), SOURCE)
        return {"sourceShortcut": SOURCE}
    if phase == "select-text":
        quiet(case)
        check(not io.port.clipboard(), "Unexpected clipboard activity before selection")
        io.key(io.page(ctx, 51, 52), CTRL + "+a")
        return {"selectedWithKeyboard": True}
    if phase in {step for _, step in READS}:
        return selected(case, phase == "snapshot")
    if phase == "post":
        io.page(ctx, 95, 290)
        return {"pointerSubmission": True}
    if phase in ("limited", "discarded"):
        return quiet(case)
    if phase == "redirect":
        quiet(case)
        lab.loop.call_soon_threadsafe(case.redirect.set)
        return {"redirectReleased": True}
    if phase == "invalidated":
        lab.wait("replacement")
        check(lab.count("replacement") == 1 and lab.count("moving") == 1 and not io.port.clipboard(),
              "Navigation replayed a document or leaked an obsolete selection")
        return {"replacement": True, "repeatedRequests": False}
    until(case.live.released, "Closing the source and parent failed to retire all views", 15)
    check(not io.port.clipboard(), "Synthetic clipboard still contains a selection")
    return {"allViewsExited": True, "clipboardCleared": True}
