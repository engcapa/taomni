"""Three live sites, rapid history, one lost renderer and explicit re-entry."""
from __future__ import annotations

import os
import signal

from ..browser_public import observe
from . import monitor, posix_metrics, recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .lab_access import IP
from .package import check


def plan(number):
    check(number == 30, "Unexpected session resilience case")
    return ("opening", "second", "third", "!click-link", "history-ready", "!double-back",
            "returned", "!double-forward", "history-finished", "!end-renderer", "renderer-lost",
            "renderer-reopened", "neighbours-live", "owner-retained", "before-close",
            "closed", "receipts", "stopped")


PAGES = {"cove": ("Sheltered cove", "#184b7e"), "dunes": ("Amber dunes", "#703450"),
         "ridge": ("Fern ridge", "#166442"), "peak": ("Cloud peak", "#983419"),
         "summit": ("Summit garden", "#6151ac")}
POINT = """
const button=document.querySelector('[data-testid=bv2-CONTROL]');
if (!button || button.matches(':disabled')) return null;
const r=button.getBoundingClientRect(), x=r.left+r.width/2, y=r.top+r.height/2;
return button.contains(document.elementFromPoint(x,y))
  ? {x,y,width:innerWidth,height:innerHeight} : null;
"""
FRAME = """
const c=[...document.querySelectorAll("[data-testid=bv2-surface] canvas")].find(c=>c.getClientRects().length);
if (!c || !c.dataset.frame) return null;
const enabled=k=>document.querySelector("[data-testid=bv2-"+k+"]:enabled")!==null;
return {back:enabled("back"),forward:enabled("forward"),
        color:[...c.getContext("2d").getImageData(12,12,1,1).data]};
"""


def document(key):
    from .operations import TEMPLATE
    title, color = PAGES[key]
    link = '<a href="peak">Climb to the peak</a>' if key == "ridge" else ""
    return (TEMPLATE.read_text(encoding="utf-8").replace("$TITLE", title).replace("$COLOR", color)
            .replace("$CONTENT", link).replace("$TASK", key).replace("$EDITION", "1"))


def prepare(case):
    from aiohttp import web
    lab = Lab(case, secure=False, paths=tuple(PAGES))
    lab.bind("dunes", host=IP)
    for key in ("ridge", "peak", "summit"):
        lab.bind(key, host="127.0.0.1")
    Input(case)
    case.pages = {}
    case.visits = {key: 0 for key in PAGES}

    async def serve(request, route):
        key = request.match_info["task"]
        check(route == "direct" and request.method == "GET" and not request.query,
              "Unexpected navigation route, method or query")
        return web.Response(text=document(key), content_type="text/html",
                            headers={"Cache-Control": "no-store", "Referrer-Policy": "no-referrer"})

    lab.extensions.update({key: serve for key in PAGES})


def network(case):
    lab = case.lab
    lab.healthy()
    for key, visits in case.visits.items():
        cached = lab.seen(key, "same")
        check(visits == lab.seen(key, "ready") == lab.seen(key, "bridge-absent")
              and cached + lab.seen(key, "loaded") == max(0, visits-1)
              and lab.count(key, "direct") == lab.count(key) == visits-cached
              and lab.seen(key, "failed") == lab.seen(key, "network") == 0,
              "A page was silently restored, fetched twice, reloaded or reached via another route")
    check(all((r["task"] == "mark" and r["method"] == "POST") or
              (r["task"] in PAGES and r["method"] == "GET") for r in lab.rows),
          "Unexpected browsing side effect")


def role(proc):
    args = posix_metrics.arguments(proc) if monitor.LINUX else proc.cmdline()
    return monitor.classify(args)


def group(tree):
    members = {}
    for proc in tree.children:
        if monitor.alive(proc):
            kind = role(proc)
            if kind in ("browser", "network", "gpu", "renderer"):
                members[monitor.process_key(proc)] = kind
    check(all(k in members.values() for k in ("browser", "network", "gpu", "renderer")),
          "The signed browser did not provide all required services")
    return members


def continuity(case):
    tree = monitor.sample(case.package)
    check(tree.host == case.active.host and tree.desktop == case.active.desktop
          and tree.roots == case.active.roots and tree.roles.keys() == case.active.roles.keys()
          and tree.executions == case.active.executions
          and case.required.items() <= group(tree).items()
          and recovery.state_files(case.package) == case.files,
          "The shared engine, unaffected renderer, service, settings or profile changed")
    return tree


def frame(case, ctx, key, tabs, *, back=False, forward=False, revisit=False):
    from .graphics import pixel
    from urllib.parse import urlsplit
    lab = case.lab
    if not revisit:
        case.visits[key] += 1
    visits = case.visits[key]
    lab.wait(key, "ready", visits)
    page = painted(case, ctx, key, number=visits-lab.seen(key, "same"), tabs=tabs, surfaces=tabs)
    expected = bytes.fromhex(PAGES[key][1][1:])

    def shown():
        status = ctx.session.execute(FRAME)
        return (status and status["back"] is back and status["forward"] is forward
                and pixel(status["color"], expected, 15))

    monitor.until(shown, "The selected page, pixels or navigation controls disagree", 6)
    uri = urlsplit(case.owner.values["compat_" + key])
    check(observe(ctx)["origin"].rstrip("/") == f"{uri.scheme}://{uri.netloc}",
          "The selected origin differs from the controlled destination")
    if revisit:
        prior = case.pages[key]
        check(prior["mount"] == page["mount"] and prior["document"] == page["document"],
              "An adjacent tab reloaded while a different renderer was lost")
    case.pages[key] = page
    network(case)
    return page


def double(case, ctx, control):
    check(control in ("back", "forward"), "Expected a history control")
    io = case.input
    window = io.desktop(ctx)
    target = ctx.session.execute(POINT.replace("CONTROL", control))
    check(target, "The active navigation control is disabled or covered")
    left, top, width, height = io.port.rect(window)
    scale = width / target["width"]
    decoration = height - scale * target["height"]
    check(.5 <= scale <= 4 and -2 <= decoration <= 100, "Unknown window decoration or scale")
    point = round(left+target["x"]*scale), round(top+decoration+target["y"]*scale)
    check(left <= point[0] < left+width and top <= point[1] < top+height, "Control outside the owned window")
    # No selector waits between physical presses. The second event can
    # arrive after Chromium changes history but before its toolbar updates.
    for _ in range(2):
        io.ensure(window)
        io.port.click(window, *point, 1)
        io.operations += 1
    return {"control": control, "physicalClicks": 2}


def candidate(previous, current):
    check(previous.items() <= current.items(), "A protected ancestor, neighbour or GPU disappeared")
    delta = [identity for identity, kind in current.items() if kind == "renderer" and identity not in previous]
    check(len(delta) == 1, "Cannot identify a unique new renderer belonging to the isolated third site")
    return delta[0]


def interrupt(case, ctx):
    from ...provenance import digest_file
    check(case.number == 30 and case.owner.case_id == "TC-BV2-COMPAT-030"
          and case.visits == dict(cove=1, dunes=1, ridge=2, peak=2, summit=0)
          and not hasattr(case, "lost"), "The isolated renderer interruption is a one-shot operation")
    tree = continuity(case)
    current = group(tree)
    identity = candidate(case.required, current)
    proc, = [p for p in tree.children if monitor.alive(p) and monitor.process_key(p) == identity]
    # Use only the independently inspected executable and exact signed lease.
    # No input or URL can name a PID, process group, path or signal.
    root, member = monitor.engine_tree(case.package, proc, tree.roots)
    entries = monitor.obj(case.package.stage / "cef-index.json")["files"]
    from pathlib import Path
    image = Path(proc.exe()).resolve(strict=True)
    check(root in tree.roles and member in entries and digest_file(image) == entries[member]["sha256"],
          "Renderer does not match the signed runtime")
    row = observe(ctx)
    check(monitor.redact(row["mount"]) == case.pages["peak"]["mount"] and row["tabs"] == row["surfaces"] == 3
          and row["sandbox"] == "enabled" and not row["error"] and row["lease"],
          "The third signed page is no longer selected")
    def confirm():
        check(monitor.alive(proc) and monitor.process_key(proc) == identity and role(proc) == "renderer"
              and proc not in (tree.host, tree.desktop) and tree.host in proc.parents()
              and monitor.discover(case.package) == (tree.desktop, tree.host)
              and monitor.runtime_roots(case.package) == tree.roots,
              "Refusing to interrupt an unknown, replaced or detached process")

    if monitor.LINUX:
        descriptor = os.pidfd_open(proc.pid)
        try:
            confirm()
            signal.pidfd_send_signal(descriptor, signal.SIGKILL)
        finally:
            os.close(descriptor)
    else:
        confirm()
        # psutil rechecks PID reuse before terminate on Windows and POSIX.
        proc.kill()
    case.lost = proc
    monitor.until(lambda: not monitor.alive(proc), "The targeted renderer did not exit", 8)
    return {"oneRendererExited": True, "identity": monitor.redact(identity), "preserved": len(case.required)}


def run(case, ctx, phase):
    if phase in ("opening", "second", "third"):
        key, count = {"opening": ("cove", 1), "second": ("dunes", 2), "third": ("ridge", 3)}[phase]
        page = frame(case, ctx, key, count)
        if count == 1:
            recovery.capture(case, ctx)
            tree = case.active
            case.first_group = case.required = group(tree)
        else:
            tree = continuity(case)
            if count == 2:
                case.required = group(tree)
        check(len({p["mount"] for p in case.pages.values()}) == count, "A new tab replaced a neighbour")
        return {"page": page, "tree": tree.proof()}
    if phase == "click-link":
        case.input.page(ctx, 84, 131)
        return {"nativeClick": True}
    if phase in ("double-back", "double-forward"):
        return double(case, ctx, phase.removeprefix("double-"))
    if phase in ("history-ready", "returned", "history-finished"):
        key = "ridge" if phase == "returned" else "peak"
        previous = case.pages["peak" if key == "ridge" else "ridge"]
        page = frame(case, ctx, key, 3, back=key == "peak", forward=key == "ridge")
        check(case.lab.seen("ridge", "click") == 1 and page["mount"] == previous["mount"]
              and page["frame"] > previous["frame"], "The history traversal lost its original tab or trusted click")
        return {"page": page, "tree": continuity(case).proof()}
    if phase == "end-renderer":
        return interrupt(case, ctx)
    if phase == "renderer-lost":
        def failed():
            row = observe(ctx)
            return (row["error"] and row["tabs"] == 3 and row["surfaces"] == 2 and not row["mount"] and row["lease"])
        monitor.until(failed, "Renderer failure did not remain on its original tab", 12)
        tree = continuity(case)
        network(case)
        return {"isolated": True, "automaticReload": False, "tree": tree.proof()}
    if phase == "renderer-reopened":
        page = frame(case, ctx, "summit", 3)
        tree = continuity(case)
        check(page["mount"] != case.pages["peak"]["mount"] and not monitor.alive(case.lost)
              and candidate(case.required, group(tree)) != monitor.process_key(case.lost),
              "The replacement reattached a dead renderer or stale binding")
        return {"page": page, "tree": tree.proof(), "replaced": True}
    if phase in ("neighbours-live", "owner-retained"):
        key, count = ("dunes", 2) if phase == "neighbours-live" else ("cove", 1)
        page = frame(case, ctx, key, count, revisit=True)
        if count == 1:
            case.required = case.first_group
        return {"page": page, "tree": continuity(case).proof()}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx, pages=3, engines=1)
    check(phase == "stopped" and not monitor.alive(case.lost), "A stale renderer survived shutdown")
    network(case)
    return recovery.stopped(case)
