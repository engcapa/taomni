"""Native Chrome Views ownership and rendered DevTools checks. Never open CDP."""
from __future__ import annotations

from pathlib import Path
import re
import time

from ..browser_public import observe
from .desktop import painted
from .desktop_input import CTRL, DEVTOOLS, MAC, Input
from .lab import Lab
from .monitor import LINUX, alive, redact, sample, until
from .package import check


def plan(_):
    return ("baseline", "!open-key", "elements", "!console", "logged", "!network", "request",
            "!inspect", "selected", "!repeat", "unique", "!toggle", "dismissed", "second", "other",
            "!close-window", "returned", "!presentation", "third", "!layout-input",
            "layout-result", "!after-layout", "layout-closed", "layout-retired")


def prepare(case):
    Lab(case, secure=False, paths=("tool-a", "tool-b", "tool-c"))
    Input(case)


def windows(case, tree):
    pids = {p.pid for p in tree.children if alive(p)}
    return {(w, p) for w, p, title in case.input.port.windows() if p in pids and "DevTools" in title}


def no_listener(tree):
    checked = 0
    for process in tree.children:
        if not alive(process):
            continue
        if LINUX:
            entry = Path("/proc", str(process.pid), "net")
            for key in ["tcp", "tcp6"]:
                check(all(line.split()[3] != "0A" for line in (entry / key).read_text().splitlines()[1:]),
                      "A listener appeared in the isolated engine namespace")
        else:
            check(not any(row.status == "LISTEN" for row in process.net_connections(kind="tcp")),
                  "An engine descendant opened a listening port")
        checked += 1
    check(checked >= 4, "Insufficient browser processes for external debugger observation")
    return checked


def visible(case, *, private=False):
    tree = sample(case.package)
    prefix = "Tao Browser · Private · DevTools · " if private else "Tao Browser · DevTools · "
    wanted = case.lab.access.origin(secure=False)
    window = case.input.select(tree.children, lambda t: t.startswith(prefix)
                               and t.removeprefix(prefix).rstrip("/") == wanted, activate=False)
    until(lambda: case.input.port.foreground() == window.handle, "The engine did not focus its tool window", 4)
    check(windows(case, tree) == {(window.handle, window.pid)}, "Duplicate or mismatched native tool windows")
    return window, tree


def text(case, label):
    def match(words):
        value = "".join(re.sub("[^a-z0-9]", "", word) for word, _, _ in words)
        return label in value
    check(case.input.text(case.tool, find=match), "Missing native panel marker")


def open_tools(case, ctx):
    owner = case.input.page(ctx)
    case.input.key(owner, DEVTOOLS)
    return {"chord": DEVTOOLS, "owned": True}


def inspect(case, ctx):
    # Restore page focus on the static header. The default point (90, 71)
    # activates the composition field. Its blinking caret can stay partly
    # visible after the wheel notch and advance the live paint sequence.
    target = case.input.page(ctx, 12, 20)
    case.input.key(target, CTRL + "+=")
    case.input.page(ctx, 310, 170, 5)
    until(lambda: case.lab.geometry and case.lab.geometry["moved"]
          and case.lab.geometry["zoomed"], "The document did not scroll and zoom together")
    # Re-evaluate after smooth scrolling. Coordinates are bounded by the
    # live textarea, current paint and native window before injecting.
    time.sleep(.55)
    info = case.lab.geometry
    # The pointer move itself can repaint the previously focused control,
    # and overlay scrollbars fade after the last scroll event. Do not bind
    # the menu to a transient frame. Never retry or rebase a stale hit.
    check(info["moved"] and info["zoomed"], "The inspect target moved back")
    case.input.page(ctx, info["x"], info["y"], button=None)
    frame = case.base["frame"]
    since = None

    def settled():
        nonlocal frame, since
        row = observe(ctx)
        check(case.lab.geometry == info and not row["error"] and not row["loading"]
              and row["lease"] and row["surfaces"] == 1 and row["sandbox"] == "enabled"
              and redact(row["mount"]) == case.base["mount"]
              and row["document"] == case.base["document"] and row["frame"] >= frame,
              "The zoomed inspect target or its owner changed")
        # Use the controlled document's own focus and blur receipts. A
        # still-focused field cannot qualify even during a pause in blinking.
        if case.lab.seen("tool-a", "focus") != case.lab.seen("tool-a", "blur"):
            frame, since = row["frame"], None
            return False
        now = time.monotonic()
        if frame != row["frame"] or since is None:
            frame, since = row["frame"], now
        return frame > case.base["frame"] and now - since >= 1.5

    until(settled, "No stable zoomed frame under the pointer", 5)
    case.input.page(ctx, info["x"], info["y"], button=3)
    return dict(button="secondary", afterScroll=True, afterZoom=True, frame=frame)


def run(case, ctx, phase):
    lab, io = case.lab, case.input
    if phase in {"presentation", "third", "layout-input", "layout-result", "after-layout", "layout-closed", "layout-retired"}:
        from . import views
        return views.run(case, ctx, phase)
    if phase == "baseline":
        case.base = painted(case, ctx, "tool-a")
        tree = sample(case.package)
        check(not windows(case, tree) and lab.count("bluejay") == 0,
              "The control document had tools open or initiated a business request")
        return {"page": case.base, "checked": no_listener(tree)}
    if phase in ("open-key", "repeat"):
        return open_tools(case, ctx)
    if phase == "elements":
        case.tool, tree = visible(case)
        text(case, "elements")
        check(not case.package.record["dock"] or not getattr(case, "views_armed", False),
              "The initial two pages must use their independent native windows")
        return {"window": redact(case.tool.handle), "visible": True, "checked": no_listener(tree)}
    if phase in ("console", "network"):
        io.focus(case.tool)
        io.click_label(case.tool, phase)
        if phase == "network":
            time.sleep(.5)
            io.page(ctx, 90, 235)
        return {"clicked": phase}
    if phase == "logged":
        text(case, "orchid")
        check(lab.count("bluejay") == 0, "An extra request preceded the network test")
        return {"panel": "Console", "marker": "ORCHID"}
    if phase == "request":
        lab.wait("tool-a", "network")
        io.focus(case.tool)
        text(case, "bluejay")
        check(lab.count("bluejay") == 1, "The network panel did not represent exactly one real fetch")
        return {"panel": "Network", "controlledRequests": 1}
    if phase == "inspect":
        return inspect(case, ctx)
    if phase == "selected":
        check(not ctx.session.execute("return !!document.querySelector('[data-testid=bv2-tool-error]')"),
              "Inspect was rejected before native tool activation")
        window, tree = visible(case)
        check(window == case.tool, "Inspect opened another native tool")
        text(case, "inspecttoola")
        text(case, "orchid")
        check(not ctx.session.execute(
            "return !!document.querySelector('[data-testid=bv2-tool-error],[data-testid=bv2-context]')"),
            "The inspect request left an error or an open page menu")
        return {"panel": "Elements", "afterScroll": True, "afterZoom": True, "checked": no_listener(tree)}
    if phase == "unique":
        window, _ = visible(case)
        check(case.tool == window and io.port.foreground() == window.handle,
              "Repeat open did not focus the original tool")
        return {"sameWindow": True, "focused": True}
    if phase == "toggle":
        window = io.page(ctx)
        io.key(window, CTRL + "+0")
        io.key(window, "F12")
        return {"chord": "F12"}
    if phase == "dismissed":
        tree = sample(case.package)
        until(lambda: not windows(case, tree), "F12 left native tools behind")
        result = painted(case, ctx, "tool-a")
        check(result["mount"] == case.base["mount"], "Tool closure replaced the original page")
        return {"page": result, "closed": True}
    if phase == "second":
        return {"beforeTools": painted(case, ctx, "tool-b", tabs=2, surfaces=2)}
    if phase == "other":
        case.tool, tree = visible(case)
        result = painted(case, ctx, "tool-b", tabs=2, surfaces=2)
        io.click_label(case.tool, "Console")
        text(case, "cinnamon")
        check(result["mount"] != case.base["mount"] and lab.count("bluejay") == 1,
              "Opening B reused A or repeated the business fetch")
        return {"page": result, "marker": "CINNAMON", "checked": no_listener(tree)}
    if phase == "close-window":
        io.focus(case.tool)
        io.key(case.tool, "Meta+w" if MAC else "Alt+F4")
        return {"nativeClose": True}
    tree = sample(case.package)
    until(lambda: not windows(case, tree), "Native close left a visible debugger")
    io.page(ctx, 319, 72)
    lab.wait("tool-b", "click")
    check(lab.count("bluejay") == 1 and lab.seen("tool-b", "click") == 1,
          "The active browser did not recover real pointer input")
    return {"clicks": 1, "page": painted(case, ctx, "tool-b", tabs=2, surfaces=2), "checked": no_listener(tree)}
