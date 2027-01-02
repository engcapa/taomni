"""Installed browser entry, user-initiated new tabs and Markdown dispatch."""
from __future__ import annotations

import os
from pathlib import Path

from ..browser_public import observe
from . import engine_lifetime, recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .monitor import alive, discover, process_key, redact, runtime_roots, sample, until
from .package import check


def plan(number):
    release = ("before-close", "closed", "receipts")
    if number == 15:
        return ("markdown", *release, "stopped")
    return ("opening", "!click-link", "child", "returned", "!click-popup", "scripted",
            "restored", *release, "reentry", *release, "blank", "restart", *release, "stopped")


def dns_queries(lab):
    path = os.getenv("TAOMNI_QA_BROWSER_DNS")
    if not path:
        return 0
    return sum(row in (lab.token + " 1", lab.token + " 28") for row in Path(path).read_text().splitlines())


def prepare(case):
    if case.number == 15:
        lab = Lab(case, secure=False, paths=("markdown",))
        case.initial_queries = dns_queries(lab)
        folder = lab.access.base / "notes"
        folder.mkdir(mode=0o700)
        target = case.owner.values["compat_markdown"]
        (folder / "site.md").write_text(f"# Browser handoff\n\n[Open controlled site]({target})\n",
                                         encoding="utf-8")
        case.owner.values["compat_notes"] = str(folder)
        return
    lab = Lab(case, secure=False, paths=("opening", "child", "scripted", "automatic", "reentry", "restart"))
    for page in ("reentry", "restart"):
        lab.options[page] = {"localState": True}
    lab.bind("opening", host="127.0.0.1")
    lab.bind("scripted", host="127.0.0.1")
    lab.options["opening"] = {"links": {
        key: case.owner.values["compat_" + key] for key in ("child", "scripted", "automatic")
    }}
    Input(case)


def cold_ready(case, ctx):
    previous = case.active
    panel = recovery.ready(ctx)
    desktop, host = until(lambda: discover(case.package), "The installed browser host did not restart", 12)
    row = observe(ctx)
    check(not alive(previous.desktop) and not alive(previous.host) and not any(map(alive, previous.children))
          and desktop != previous.desktop and host != previous.host,
          "The original desktop or browser host survived a cold restart")
    check(panel and not panel["trouble"] and panel["session"] != case.panel["session"]
          and panel["closed"] == panel["retired"] == 0 and recovery.state_files(case.package) == case.files,
          "The verified module did not load a new session with the same preferences")
    check(row["tabs"] == 1 and row["empty"] and not row["error"] and not row["surfaces"] and not row["lease"]
          and not runtime_roots(case.package) and not case.lab.count("automatic") and not case.lab.count("restart")
          and all(case.lab.count(key) == 1 for key in ("opening", "child", "scripted", "reentry")),
          "Reopening the rail silently restored a page, owner lease or previously approved request")
    case.cold = (desktop, host, panel["session"])
    return {"desktop": redact(process_key(desktop)), "host": redact(process_key(host)),
            "session": redact(panel["session"]), "retained": True, "automaticNavigation": False}


def run(case, ctx, phase):
    if phase == "blank":
        return cold_ready(case, ctx)
    if phase == "restart":
        page = painted(case, ctx, "restart")
        case.lab.wait("restart", "same")
        previous, files = case.active, case.files
        evidence = recovery.capture(case, ctx)
        check(case.cold == (case.active.desktop, case.active.host, case.panel["session"])
              and set(previous.roots).isdisjoint(case.active.roots)
              and set(previous.roles).isdisjoint(case.active.roles)
              and files == case.files and not case.lab.count("automatic"),
              "The cold page reused a retired owner or switched host, session or identity")
        case.pages = 1
        return {"page": page, "retainedStorage": True, **evidence,
                **engine_lifetime.hold(case, case.active, fresh=True)}

    if phase in ("opening", "markdown", "reentry"):
        page = painted(case, ctx, phase, tabs=2 if phase == "markdown" else 1)
        if phase in ("opening", "markdown"):
            case.lab.wait(phase, "online")
            check(not case.lab.seen(phase, "offline"), "A loaded web page reports that the browser is offline")
        if phase == "markdown" and case.package.record.get("namespaceSdk"):
            page["resolverQueries"] = dns_queries(case.lab) - case.initial_queries
            check(page["resolverQueries"] > 0, "No DNS traffic after the host-only setup checks")
        if phase == "reentry":
            case.lab.wait(phase, "different")
        previous = getattr(case, "active", None)
        evidence = recovery.capture(case, ctx)
        if previous:
            check(previous.host == case.active.host and set(previous.roots).isdisjoint(case.active.roots)
                  and not set(previous.roles).intersection(case.active.roles),
                  "The second visit lost its host or recycled a retired browser")
        case.opening = page
        case.pages = 1
        if case.number == 14:
            evidence.update(engine_lifetime.hold(case, case.active, fresh=True))
        return {"page": page, **evidence}
    if phase in ("click-link", "click-popup"):
        if phase == "click-link":
            case.input.link_hover(ctx)
        case.input.page(ctx, x=84 if phase == "click-link" else 245, y=131)
        return {"nativeClick": True, **({"cursor": ["pointer", "default", "pointer"]}
                                       if phase == "click-link" else {})}
    if phase in ("child", "scripted", "returned", "restored"):
        child = phase in ("child", "scripted")
        page = painted(case, ctx, phase if child else "opening",
                       tabs=2 if child else 1, surfaces=2 if child else 1)
        tree = sample(case.package)
        check(tree.host == case.active.host and tree.roots == case.active.roots
              and (page["mount"] != case.opening["mount"]) == child
              and not case.lab.count("automatic"), "A popup bypassed user intent or replaced the opener")
        case.pages += int(child)
        return {"page": page, "sameOwner": True, "automaticRequests": 0,
                **engine_lifetime.hold(case, tree)}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        result = recovery.released(case, ctx)
        if case.number == 14:
            result.update(engine_lifetime.drained(case))
        return result
    if phase == "receipts":
        return recovery.receipts(case, ctx, pages=case.pages)
    check(phase == "stopped" and not case.lab.count("automatic"), "Unexpected popup or shutdown")
    return recovery.stopped(case)
