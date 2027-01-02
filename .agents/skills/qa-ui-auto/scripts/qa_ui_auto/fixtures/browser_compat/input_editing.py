"""Native page input, clipboard and CEF hit testing with a disposable clipboard."""
from pathlib import Path

from . import recovery
from .desktop import painted
from .desktop_input import CTRL, Input
from .lab import Lab
from .monitor import sample
from .package import check


def plan(number):
    check(number == 25, "Unknown input fixture")
    return ("editing-ready", "!edit-clipboard", "editing-result", "!link-menu", "link-copied",
            "!link-menu", "link-opened", "editing-restored", "before-close", "closed", "receipts", "stopped")


def prepare(case):
    lab = Lab(case, secure=False, paths=("editing", "destination"))
    Input(case)
    check(not case.input.port.clipboard(), "The disposable desktop must start with an empty clipboard")
    case.stack.callback(case.input.clear)

    async def serve(request, route):
        from aiohttp import web
        check(route == "direct" and request.method == "GET" and not request.query, "Unexpected form request")
        return web.Response(text=Path(__file__).with_suffix(".html").read_text(encoding="utf-8"),
                            content_type="text/html", headers={"Cache-Control": "no-store"})

    lab.extensions["editing"] = serve


def operate(case, ctx):
    io, lab = case.input, case.lab
    window = io.page(ctx, x=55, y=68)
    io.page(ctx, x=55, y=68)
    try:
        io.key(window, CTRL + "+c")
        check(io.clipboard(lab.token) == lab.token, "Double click did not copy the exact selected word")
        io.key(window, "Tab")
        io.key(window, CTRL + "+v")
        io.clear()
        check(not io.port.clipboard(), "A copied value survived cleanup")
        io.key(window, CTRL + "+a")
        io.key(window, CTRL + "+x")
        check(io.clipboard(lab.token) == lab.token, "Cut did not replace the empty clipboard")
    finally:
        io.clear()
    return dict(modifier=CTRL, trustedClicks=2, nativeClipboard=True)


def run(case, ctx, phase):
    io, lab = case.input, case.lab
    check(not lab.seen("editing", "failed"), "Unexpected input sequence, page bridge or clipboard data")
    if phase == "editing-ready":
        page = painted(case, ctx, "editing")
        case.opening = page["mount"]
        return {"content": page, **recovery.capture(case, ctx)}
    if phase == "edit-clipboard":
        return operate(case, ctx)
    if phase == "editing-result":
        lab.wait("editing", "exact")
        check(lab.seen("editing", "exact") == 1 and not lab.seen("editing", "failed")
              and not io.port.clipboard() and not lab.count("destination"), "Unexpected editing result")
        return dict(trustedPaste=True, trustedCut=True, tabTraversal=True, clipboardCleared=True)
    if phase == "link-menu":
        check(not lab.count("destination"), "The context click navigated unexpectedly")
        io.page(ctx, x=96, y=176, button=3)
        return {"rightClick": True}
    if phase == "link-copied":
        expected = case.owner.values["compat_destination"]
        try:
            check(io.clipboard(lab.token) == expected, "A different target was copied")
        finally:
            io.clear()
        check(not io.port.clipboard() and not lab.count("destination"), "Copy navigated or left clipboard data")
        return {"exactLink": True, "cleared": True}
    if phase == "link-opened":
        page = painted(case, ctx, "destination", tabs=2, surfaces=2)
        check(page["mount"] != case.opening and lab.count("editing") == 1, "The original tab was replaced")
        return page
    if phase == "editing-restored":
        page = painted(case, ctx, "editing")
        current = sample(case.package)
        check(page["mount"] == case.opening and current.host == case.active.host
              and current.roots == case.active.roots and lab.count("destination") == 1,
              "Closing the child lost or reloaded the original page or changed its identity")
        case.active = current
        return page
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    if phase == "receipts":
        return recovery.receipts(case, ctx, pages=2)
    check(phase == "stopped", "Unknown input phase")
    return recovery.stopped(case)
