"""Installed browser entry, user-initiated new tabs and Markdown dispatch."""
from __future__ import annotations

from . import recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .monitor import sample
from .package import check


def plan(number):
    release = ("before-close", "closed", "receipts")
    if number == 15:
        return ("markdown", *release, "stopped")
    return ("opening", "!click-link", "child", "returned", "!click-popup", "scripted",
            "restored", *release, "reentry", *release, "stopped")


def prepare(case):
    if case.number == 15:
        lab = Lab(case, secure=False, paths=("markdown",))
        folder = lab.access.base / "notes"
        folder.mkdir(mode=0o700)
        target = case.owner.values["compat_markdown"]
        (folder / "site.md").write_text(f"# Browser handoff\n\n[Open controlled site]({target})\n",
                                         encoding="utf-8")
        case.owner.values["compat_notes"] = str(folder)
        return
    lab = Lab(case, secure=False, paths=("opening", "child", "scripted", "automatic", "reentry"))
    lab.bind("opening", host="127.0.0.1")
    lab.bind("scripted", host="127.0.0.1")
    lab.options["opening"] = {"links": {
        key: case.owner.values["compat_" + key] for key in ("child", "scripted", "automatic")
    }}
    Input(case)


def run(case, ctx, phase):
    if phase in ("opening", "markdown", "reentry"):
        page = painted(case, ctx, phase, tabs=2 if phase == "markdown" else 1)
        previous = getattr(case, "active", None)
        evidence = recovery.capture(case, ctx)
        if previous:
            check(previous.host == case.active.host and set(previous.roots).isdisjoint(case.active.roots)
                  and not set(previous.roles).intersection(case.active.roles),
                  "The second visit lost its host or recycled a retired browser")
        case.opening = page
        case.pages = 1
        return {"page": page, **evidence}
    if phase in ("click-link", "click-popup"):
        case.input.page(ctx, x=84 if phase == "click-link" else 245, y=131)
        return {"nativeClick": True}
    if phase in ("child", "scripted", "returned", "restored"):
        child = phase in ("child", "scripted")
        page = painted(case, ctx, phase if child else "opening",
                       tabs=2 if child else 1, surfaces=2 if child else 1)
        tree = sample(case.package)
        check(tree.host == case.active.host and tree.roots == case.active.roots
              and (page["mount"] != case.opening["mount"]) == child
              and not case.lab.count("automatic"), "A popup bypassed user intent or replaced the opener")
        case.pages += int(child)
        return {"page": page, "sameOwner": True, "automaticRequests": 0}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx, pages=case.pages)
    check(phase == "stopped" and not case.lab.count("automatic"), "Unexpected popup or shutdown")
    return recovery.stopped(case)
