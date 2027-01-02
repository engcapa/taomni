"""Native installed-workbench lifecycle, IME, storage separation and recovery."""
from __future__ import annotations

import os
import platform
import time

from ..browser_public import observe
from . import recovery
from .desktop_input import CTRL, Input
from .lab import Lab
from .monitor import alive, redact, sample, until
from .package import check


def plan(_):
    return ("first", "shared", "!composition", "!scroll-zoom", "restored", "isolated", "private",
            "private-closed", "identity-closed", "before-close", "closed", "receipts", "restart",
            "!interrupt", "lost", "reconnected", "replaced", "before-close", "closed", "receipts", "stopped")


def prepare(case):
    lab = Lab(case, secure=False, paths=("first", "second", "atlas", "private", "restart", "replaced"))
    lab.options = {k: {"localState": True} for k in lab.paths}
    Input(case)


def painted(case, ctx, key, *, tabs=1, surfaces=1, route="direct", number=1, lease=True,
            policy="chromeDefault", previous=None, origin=None):
    lab = case.lab
    lab.wait(key, minimum=number)
    def complete():
        row = observe(ctx)
        check(not row["error"], "A controlled page navigation failed")
        # The origin can post ready before the host has delivered OnLoadEnd
        # and the new paint to React. Do not start the stability interval on
        # a previous document, even if the same canvas already looks detailed.
        if previous is not None:
            check(redact(row["mount"]) == previous["mount"], "Same-tab navigation replaced its surface")
            if row["document"] <= previous["document"] or row["frame"] <= previous["frame"]:
                return None
        if origin is not None and row["origin"].removesuffix("/") != origin:
            return None
        if (row["tabs"] == tabs and row["surfaces"] == surfaces
                and row["mount"] and row["frame"] > 0 and row["document"] > 0 and not row["loading"]
                and (row["lease"] or not lease) and row["sandbox"] == "enabled"
                and row["transport"] == policy
                and row["colors"] >= 6 and row["detail"] >= 150
                and row["width"] >= 128 and row["height"] >= 96):
            return row
    first = until(complete, "Missing live sandboxed content or the expected tab count", 12)
    time.sleep(.25)
    last = complete()
    check(last and first["mount"] == last["mount"] and first["document"] == last["document"]
          and last["frame"] >= first["frame"],
          "Unstable content or replaced surface")
    check(lab.count(key, route) == number and lab.count(key) == number,
          "Unexpected request count or route in the actual document")
    lab.wait(key, "bridge-absent", number)
    return dict(mount=redact(last["mount"]), frame=last["frame"], detail=last["detail"],
                document=last["document"], route=route, width=last["width"], height=last["height"])


def first(case, ctx):
    case.primary = sample(case.package)
    case.initial_panel = recovery.ready(ctx)
    case.opening = painted(case, ctx, "first")
    case.lab.wait("first", "different")
    check(case.initial_panel and case.initial_panel["closed"] == case.initial_panel["retired"] == 0,
          "The clean profile has unexpected retirement counters")
    return {"first": case.opening, "owner": case.primary.proof()}


def shared(case, ctx):
    page = painted(case, ctx, "second", tabs=2, surfaces=2)
    case.lab.wait("second", "same")
    tree = sample(case.package)
    check(tree.host == case.primary.host and tree.roots == case.primary.roots
          and tree.roles.keys() == case.primary.roles.keys() and page["mount"] != case.opening["mount"],
          "Two same-identity pages failed to share a single lease and storage")
    case.second = page
    return {"owner": tree.proof(), "second": page, "storageShared": True}


def scroll(case, ctx):
    lab, io = case.lab, case.input
    window = io.page(ctx, 320, 74)
    lab.wait("second", "click")
    lab.wait("second", "blur")
    io.page(ctx, 200, 148, 5)
    lab.wait("second", "scrolled")
    io.key(window, CTRL + "+=")
    lab.wait("second", "resized")
    io.key(window, CTRL + "+0")
    check(lab.seen("second", "click") == 1 and lab.seen("second", "exact") == 1,
          "Duplicate native pointer or text commit")
    page = painted(case, ctx, "second", tabs=2, surfaces=2)
    check(page["mount"] == case.second["mount"] and page["frame"] > case.second["frame"],
          "No new frame after physical input and native zoom")
    return {"page": page, "click": True, "scrolled": True, "zoomChanged": True}


def identities(case, ctx, phase):
    if phase == "restored":
        page = painted(case, ctx, "first")
        tree = sample(case.package)
        check(tree.roots == case.primary.roots and case.opening["mount"] == page["mount"],
              "Closing one page replaced the initial owner")
        return {"page": page, "retained": True}
    if phase == "isolated":
        page = painted(case, ctx, "atlas")
        case.lab.wait("atlas", "different")
        tree = case.atlas = sample(case.package, instances=2)
        check(case.primary.roots.keys() < tree.roots.keys()
              and not any(path.parent.name == "volatile" for path, _ in tree.roots.values()),
              "Two persistent identities did not get different roots")
        case.files = recovery.state_files(case.package)
        return {"page": page, "trees": tree.proof()}
    if phase == "private":
        page = painted(case, ctx, "private", tabs=2, surfaces=2)
        case.lab.wait("private", "different")
        tree = sample(case.package, instances=3)
        case.temp, = [path for path, _ in tree.roots.values() if path.parent.name == "volatile"]
        check(case.atlas.roots.keys() < tree.roots.keys() and recovery.state_files(case.package) == case.files,
              "Private browsing modified a persistent preference or reused storage")
        return {"page": page, "trees": tree.proof()}
    if phase == "private-closed":
        until(lambda: not os.path.lexists(case.temp), "The private profile did not retire", 15)
        check(sample(case.package, instances=2).roots == case.atlas.roots,
              "Private closure changed a persistent identity")
        return {"clean": True, "page": painted(case, ctx, "atlas")}
    until(lambda: not any((p / ".cef-owner").exists() for marker, (p, _) in case.atlas.roots.items()
                          if marker not in case.primary.roots), "The secondary lease did not retire", 15)
    case.active = sample(case.package)
    case.panel = case.initial_panel
    check(case.active.roots == case.primary.roots and case.active.host == case.primary.host,
          "Secondary close damaged the original identity")
    return {"original": painted(case, ctx, "first"), "independent": True}


def run(case, ctx, phase):
    if phase == "first":
        return first(case, ctx)
    if phase == "shared":
        return shared(case, ctx)
    if phase == "composition":
        result = case.input.ime(ctx, "second")
        if platform.system() == "Linux":
            check(ctx.session.execute("""
                const bound = document.querySelectorAll("[data-bv2-preedit=active]");
                return bound.length === 1 && bound[0] === document.activeElement &&
                       bound[0].matches('[data-testid=bv2-page-input]:not([readonly])');
            """) is True, "Inline preedit is not scoped to the one focused browser input")
            result["inlinePreedit"] = True
        return result
    if phase == "scroll-zoom":
        return scroll(case, ctx)
    if phase == "restart":
        case.before_restart = case.primary
        page = painted(case, ctx, "restart")
        case.lab.wait("restart", "same")
        check(not alive(case.before_restart.host) and not alive(case.before_restart.desktop)
              and recovery.state_files(case.package) == case.files, "The desktop did not cold-start cleanly")
        result = recovery.capture(case, ctx, identities=2)
        check(set(case.active.roots).isdisjoint(case.primary.roots), "The restart reused an old lease")
        return {"page": page, **result}
    if phase == "replaced":
        page = painted(case, ctx, "replaced")
        case.lab.wait("replaced", "same")
        return {"page": page, **recovery.capture(case, ctx, repeat=True, identities=2)}
    if phase == "receipts":
        first_run = not hasattr(case, "before_restart")
        return recovery.receipts(case, ctx, pages=3 if first_run else 1, engines=2 if first_run else 1)
    if phase in ("before-close", "interrupt", "stopped"):
        return {"before-close": recovery.closing, "interrupt": recovery.interrupt,
                "stopped": recovery.stopped}[phase](case)
    if phase in ("closed", "lost", "reconnected"):
        return {"closed": recovery.released, "lost": recovery.disconnected,
                "reconnected": recovery.reconnected}[phase](case, ctx)
    return identities(case, ctx, phase)
