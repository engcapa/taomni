"""Additional native layout proof after the two ordinary, independent windows."""
from __future__ import annotations

import os

from .desktop import painted
from .monitor import redact, sample, until
from .package import check, obj
from .tools import no_listener, text, visible, windows

TITLE = "Tao Browser · Views prototype"


def choose(case, tree):
    # This influences only the presentation of the next new browser.
    # It cannot approve a navigation, change permissions or select a URL.
    check(case.number == 9 and not windows(case, tree), "Unexpected owner for the Views comparison")
    case.views_armed = case.package.record["dock"]
    if not case.views_armed:
        return {"presentation": "independent"}
    profile = obj(case.package.preferences())["profile"]
    root = case.package.home / "data"
    available = [root / "cef" / item["id"] for item in profile["identities"]
                 if (root / "cef" / item["id"]).is_dir()]
    check(len(available) == 1 and any(path == root for path, _ in tree.roots.values()),
          "The comparison must own exactly one active persistent profile")
    cache, = available
    check(cache.resolve(strict=True) == cache, "Indirect comparison cache")
    flag = cache / ".qa-views-target"
    with flag.open("xb") as stream:
        stream.write(b"views")
    stat = flag.stat()

    def cleanup():
        if os.path.lexists(flag):
            check(not flag.is_symlink() and os.path.samestat(stat, flag.stat())
                  and flag.read_bytes() == b"views", "Replaced Views marker")
            flag.unlink()

    case.stack.callback(cleanup)
    case.disarm_views = cleanup
    return {"presentation": "views-prototype", "initial": "Alloy"}


def third(case, ctx, tree):
    case.lab.wait("tool-c", "bridge-absent")
    check(case.lab.count("tool-c") == 1 and not windows(case, tree), "Repeated load or premature debugger")
    if not case.views_armed:
        return {"independent": painted(case, ctx, "tool-c", tabs=3, surfaces=3)}
    case.disarm_views()
    target = case.views_target = case.input.select(tree.children, lambda title: title == TITLE)
    case.input.text(target, find=lambda words: any(word == "compose" for word, _, _ in words))
    case.bounds = case.input.port.rect(target)
    return {"owned": redact(target.handle), "size": list(case.bounds[2:]), "displayed": True}


def left_and_right(case, window):
    frame = case.input.capture(window)
    logical_width = case.input.port.rect(window)[2]
    ratio = frame.width / logical_width
    def positioned(words):
        left = [(x, y) for word, x, y in words if word == "compose"]
        right = [(x, y) for word, x, y in words if word.strip(".,:[]{}<>") == "console"]
        if len(left) == 1 and right and left[0][0] < .55 * logical_width and right[0][0] > .55 * logical_width:
            return [round(left[0][0]), round(left[0][1]), round(right[0][0]), ratio]
        return None
    return case.input.text(window, find=positioned)


def interact(case):
    window, tree = visible(case)
    case.tool = window
    case.input.click_label(window, "Console")
    text(case, "sapphire")
    if not case.views_armed:
        return {"independent": True, "native": redact(window.handle)}
    check((window.handle, window.pid) == (case.views_target.handle, case.views_target.pid)
          and case.input.port.rect(window) == case.bounds,
          "DevTools did not attach inside the same native window")
    case.lab.wait("tool-c", "compact")
    left, top, right, scale = left_and_right(case, window)
    case.input.button(window, left, top)
    case.lab.wait("tool-c", "focus")
    case.input.port.ime(window, lambda chord: case.input.key(window, chord))
    case.lab.wait("tool-c", "typing", seconds=5)
    case.lab.wait("tool-c", "exact", seconds=10)
    case.lab.wait("tool-c", "composed", seconds=10)
    return {"window": redact(window.handle), "left": left, "right": right, "scale": scale,
            "sameOwner": True, "checked": no_listener(tree), "ime": "x你好"}


def run(case, ctx, phase):
    tree = sample(case.package)
    if phase == "presentation":
        return choose(case, tree)
    if phase == "third":
        return third(case, ctx, tree)
    if phase == "layout-input":
        return interact(case)
    if phase == "layout-result":
        check(case.lab.count("tool-c") == 1 and case.lab.count("bluejay") == 1,
              "The presentation replayed a document or business request")
        if case.views_armed:
            check(all(case.lab.seen("tool-c", label) == 1 for label in ("compact", "exact", "composed"))
                  and not case.lab.seen("tool-c", "composition-error"),
                  "Untrusted or duplicate composition in the docked page")
        text(case, "sapphire")
        return {"views": case.views_armed, "console": "SAPPHIRE", "checked": no_listener(tree)}
    if phase == "after-layout":
        until(lambda: not windows(case, tree), "The developer surface remained visible")
        if case.views_armed:
            case.lab.wait("tool-c", "expanded")
            target = case.input.select(tree.children, lambda title: title == TITLE)
            check(target == case.views_target and case.bounds == case.input.port.rect(target),
                  "The prototype replaced its native page or window")
            case.input.click_label(target, "Submit")
        else:
            case.input.page(ctx, 320, 71)
        return {"nativeClick": True}
    if phase == "layout-closed":
        case.lab.wait("tool-c", "click")
        check(case.lab.seen("tool-c", "click") == 1 and case.lab.count("tool-c") == 1,
              "The third page lost input or navigation continuity")
        return {"inputRetained": True}
    check(phase == "layout-retired", "Unknown layout operation")
    if case.views_armed:
        until(lambda: all(h != case.views_target.handle for h, _, _ in case.input.port.windows()),
              "A dock prototype survived its owning tab")
    check(not windows(case, tree) and case.lab.count("tool-c") == 1,
          "The additional tool or request outlived the inspected tab")
    return {"retired": True, "checked": no_listener(tree)}
