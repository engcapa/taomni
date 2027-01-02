"""Common desktop operations on actual signed CEF pages, with a local HTTP witness."""
from __future__ import annotations

from pathlib import Path
from urllib.parse import urlsplit

from ..browser_public import observe
from . import engine_lifetime, history_socket, recovery
from .desktop import painted
from .desktop_input import CTRL, Input
from .lab import Lab
from .monitor import discover, runtime_roots, sample, until
from .package import check


DOCUMENTS = {
    "journal": ("Trail notes", "#184b7e", '<a href="article">Read the guide</a>'),
    "article": ("Walking guide", "#0b7557",
                '<section id="north">North lookout at Fjordstone.</section>'
                '<section id="south">South path to Fjordstone.</section>'),
    "map": ("Route map", "#9b3750", '<p>Take the west trail to reach the station.</p>'),
}
TEMPLATE = Path(__file__).with_name("operations.html")


def plan(number):
    check(number == 16, "Invalid desktop operation scenario")
    return ("!select-text", "opening", "!click-link", "second", "returned", "restored", "repeat",
            "!scroll-zoom", "repainted", "!open-key", "!layout-input", "matched",
            "blank", "third", "switched", "selected", "original-intact", "reopened", "retained",
            "before-close", "closed", "receipts", "stopped")


def document(key, edition):
    title, color, content = DOCUMENTS[key]
    html = (TEMPLATE.read_text(encoding="utf-8").replace("$TITLE", title)
            .replace("$COLOR", color).replace("$CONTENT", content)
            .replace("$TASK", key).replace("$EDITION", str(edition)))
    return history_socket.instrument(key, edition, html)


def prepare(case):
    lab = Lab(case, secure=False, paths=tuple(DOCUMENTS))
    # These two tasks are scroll observations, never navigable targets.
    lab.paths.update(("north", "south"))
    case.sockets = history_socket.HistorySockets(lab)

    async def serve(request, route):
        from aiohttp import web
        key = request.match_info["task"]
        check(key in DOCUMENTS and route == "direct" and request.method == "GET" and not request.query,
              "Unexpected navigation method, query or proxy")
        cache = "no-cache" if key == "journal" else "no-store"
        return web.Response(text=document(key, lab.count(key)), content_type="text/html",
                            headers={"Cache-Control": cache, "Referrer-Policy": "no-referrer"})

    lab.extensions.update({key: serve for key in DOCUMENTS})
    Input(case)
    check(not case.input.port.clipboard(), "The owned desktop clipboard must start empty")
    case.stack.callback(case.input.clear)
    case.expected = {key: 0 for key in DOCUMENTS}
    case.map_mounts = set()


def address(ctx):
    return ctx.session.execute("""
        const e = document.querySelector('[data-testid=bv2-workbench] [data-testid=bv2-address]');
        if (!e || e.disabled || document.activeElement !== e) return null;
        return {value:e.value, selected:e.selectionStart===0 && e.selectionEnd===e.value.length};
    """)


def clipboard(case, ctx):
    io = case.input
    window = io.desktop(ctx)
    target = case.owner.values["compat_journal"]
    check(not io.port.clipboard(), "An unrelated clipboard item appeared before the copy")
    io.key(window, CTRL + "+l")
    until(lambda: address(ctx) == {"value": target, "selected": True}, "Address shortcut did not select the URL", 4)
    try:
        io.key(window, CTRL + "+c")
        check(io.clipboard(target) == target, "The native clipboard does not contain exactly the selected address")
        io.key(window, "BackSpace")
        until(lambda: (address(ctx) or {}).get("value") == "", "The selected field did not clear", 3)
        io.key(window, CTRL + "+v")
        until(lambda: (address(ctx) or {}).get("value") == target, "Pasting changed the URL or its destination", 4)
    finally:
        io.clear()
    check(not io.port.clipboard() and not case.lab.rows, "Clipboard cleanup failed or editing navigated early")
    return {"shortcut": CTRL + "+L", "exactCopy": True, "cleared": True, "exactPaste": True}


def traffic(lab, expected):
    lab.healthy()
    for key in DOCUMENTS:
        check(lab.count(key) == lab.count(key, "direct") == expected[key],
              "An operation fetched the wrong document, route or request count")
    history_socket.audit(lab, expected)
    check(all((row["task"] in (*DOCUMENTS, *history_socket.STREAMS) and row["method"] == "GET") or
              (row["task"] == "mark" and row["method"] == "POST") for row in lab.rows),
          "An unexpected method or endpoint was used")


def arrival(case, key, visits, *, history=False, reload=False):
    lab = case.lab
    lab.wait(key, "ready", visits)
    # A restored back/forward cache entry raises pageshow with persisted=true
    # instead of issuing another GET. A no-store reload must always fetch.
    cached, loaded = lab.seen(key, "same"), lab.seen(key, "loaded")
    check(lab.seen(key, "ready") == lab.seen(key, "bridge-absent") == visits
          and not lab.seen(key, "failed") and cached + loaded == int(history or reload)
          and lab.seen(key, "network") == int(reload),
          "Missing trusted page arrival, history traversal or explicit reload")
    case.expected[key] += 0 if history and cached else 1
    if key == "map" or (key == "journal" and visits == 1):
        lab.wait(key, "socket", visits, seconds=8)
    traffic(lab, case.expected)


# Only inspect visible toolbar state and pixels of the application's own
# canvas. No evaluation in the visited site or substitute screenshots.
CONTROLS = """
const root=document.querySelector('[data-testid=bv2-workbench]');
const canvas=root?.querySelector('[data-testid=bv2-surface] canvas');
if (!canvas?.dataset.frame || !canvas.getClientRects().length) return null;
function available(name) {
  const control=root.querySelector('[data-testid=bv2-'+name+']');
  return control && !control.matches(':disabled');
}
return {back:available('back'), forward:available('forward'), reload:available('reload'),
        color:[...canvas.getContext('2d').getImageData(12,12,1,1).data]};
"""


def controls(state, key, back, forward):
    if not state:
        return False
    expected = bytes.fromhex(DOCUMENTS[key][1][1:])
    pixel = state["color"]
    return (state["back"] is back and state["forward"] is forward and state["reload"] is True
            and len(pixel) == 4 and pixel[3] == 255
            and all(abs(a-b) <= 15 for a, b in zip(pixel[:3], expected)))


def frame(case, ctx, key, *, back=False, forward=False, tabs=1):
    page = painted(case, ctx, key, number=case.expected[key], tabs=tabs, surfaces=tabs)
    until(lambda: controls(ctx.session.execute(CONTROLS), key, back, forward),
          "The visible history controls or document color do not match the selected page", 5)
    current = observe(ctx)
    uri = urlsplit(case.owner.values["compat_" + key])
    check(current["origin"].rstrip("/") == f"{uri.scheme}://{uri.netloc}" and not current["error"],
          "Unexpected visible page origin or error")
    traffic(case.lab, case.expected)
    if hasattr(case, "active"):
        check(discover(case.package) == (case.active.desktop, case.active.host)
              and runtime_roots(case.package) == case.active.roots,
              "Browsing switched signed hosts or identity leases")
        page.update(engine_lifetime.hold(case, sample(case.package)))
    return page


def same_tab(case, ctx, phase):
    key = "journal" if phase == "returned" else "article"
    if phase == "second":
        case.lab.wait("journal", "click")
        check(case.lab.seen("journal", "click") == 1, "Expected a single trusted same-tab link click")
    visits = {"second": 1, "returned": 2, "restored": 2, "repeat": 3}[phase]
    arrival(case, key, visits, history=phase in ("returned", "restored"), reload=phase == "repeat")
    page = frame(case, ctx, key, back=key == "article", forward=key == "journal")
    check(page["mount"] == case.original_page["mount"] and page["frame"] > case.last_page["frame"],
          "Navigation created a different tab or left the previous frame on screen")
    case.last_page = page
    return {"page": page, "requests": dict(case.expected), "visits": visits, "sameSurface": True,
            "webSocket": case.sockets.history(phase, page)}


def zoom(case, ctx):
    io, lab = case.input, case.lab
    window = io.page(ctx, 12, 175)
    io.key(window, CTRL + "+=")
    lab.wait("article", "expanded", seconds=6)
    io.key(window, CTRL + "+0")
    lab.wait("article", "compact", seconds=6)
    check(lab.seen("article", "expanded") == lab.seen("article", "compact") == 1,
          "Zoom changed more than once or failed to return to its original ratio")
    return {"zoomIn": CTRL + "+=", "reset": CTRL + "+0", "ratioRestored": True}


def find(case, ctx):
    io, lab = case.input, case.lab
    window = io.desktop(ctx)
    active = """const e=document.activeElement;
                return e?.dataset.testid==='bv2-find-query' ? e.value : null;"""
    check(ctx.session.execute(active) == "Fjordstone" and
          not lab.seen("north", "scrolled") and not lab.seen("south", "scrolled"),
          "Find started at the wrong field, text or page position")
    for chord, key, count in (("Enter", "north", 1), ("Enter", "south", 1), ("Shift+Enter", "north", 2)):
        io.key(window, chord)
        lab.wait(key, "scrolled", count, seconds=6)
        check(ctx.session.execute(active) == "Fjordstone", "Find changed focus or dropped the query")
    io.key(window, "Escape")
    check(ctx.session.execute(active) == "", "First Escape must clear the search text")
    io.key(window, "Escape")
    until(lambda: ctx.session.execute("return document.activeElement?.dataset.testid==='bv2-page-input'"),
          "Closing Find did not restore page focus", 4)
    check(lab.seen("north", "scrolled") == 2 and lab.seen("south", "scrolled") == 1,
          "Find skipped a match or advanced more than once")
    return {"next": 2, "previous": 1, "focusReturned": True}


def tabs(case, ctx, phase):
    if phase == "blank":
        state = observe(ctx)
        check(state["tabs"] == 2 and state["surfaces"] == 1 and state["empty"] and not state["error"]
              and not state["mount"], "New tab exposed a previous address or started an engine")
        traffic(case.lab, case.expected)
        return {"blank": True, "originalRetained": True}
    if phase in ("third", "reopened"):
        arrival(case, "map", 1 if phase == "third" else 2)
        page = frame(case, ctx, "map", tabs=2)
        check(page["mount"] not in case.map_mounts and page["mount"] != case.original_page["mount"],
              "A new page reused a closed surface or replaced its opener")
        case.map_mounts.add(page["mount"])
        case.map_page = page
        tree = sample(case.package)
        check(tree.roots == case.active.roots and tree.host == case.active.host
              and set(tree.roles) == set(case.active.roles), "An extra browser process tree was launched")
    elif phase == "selected":
        page = frame(case, ctx, "map", tabs=2)
        check(page["mount"] == case.map_page["mount"], "Returning to the second tab replaced it")
    else:
        page = frame(case, ctx, "article", back=True, tabs=2 if phase == "switched" else 1)
        check(page["mount"] == case.original_page["mount"] and page["document"] == case.last_page["document"],
              "Switching or closing a tab replaced the original document or its history")
    return {"page": page, "requests": dict(case.expected), "distinctTabs": len(case.map_mounts) + 1,
            "webSocket": case.sockets.tab(phase, page)}


def run(case, ctx, phase):
    if phase == "select-text":
        return clipboard(case, ctx)
    if phase == "opening":
        arrival(case, "journal", 1)
        case.original_page = case.last_page = frame(case, ctx, "journal")
        evidence = recovery.capture(case, ctx)
        evidence.update(engine_lifetime.hold(case, case.active, fresh=True))
        check(case.panel["closed"] == case.panel["retired"] == 0, "Unexpected previous close receipts")
        return {"page": case.original_page, "webSocket": case.sockets.opened("journal", 1, case.original_page),
                **evidence}
    if phase == "click-link":
        case.input.link_hover(ctx)
        case.input.page(ctx, 84, 131)
        return {"nativeClick": True, "cursorTransition": True}
    if phase in ("second", "returned", "restored", "repeat"):
        return same_tab(case, ctx, phase)
    if phase == "scroll-zoom":
        return zoom(case, ctx)
    if phase == "open-key":
        case.input.key(case.input.desktop(ctx), CTRL + "+f")
        return {"find": CTRL + "+F"}
    if phase == "layout-input":
        return find(case, ctx)
    if phase in ("repainted", "matched"):
        page = frame(case, ctx, "article", back=True)
        check(page["mount"] == case.last_page["mount"] and page["document"] == case.last_page["document"]
              and page["frame"] > case.last_page["frame"], "Zoom or find did not repaint the same article")
        case.last_page = page
        return {"article": page, "sameDocument": True}
    if phase in ("blank", "third", "switched", "selected", "original-intact", "reopened", "retained"):
        return tabs(case, ctx, phase)
    if phase == "before-close":
        case.sockets.drained()
        return recovery.closing(case)
    if phase == "closed":
        return {**recovery.released(case, ctx), **engine_lifetime.drained(case)}
    if phase == "receipts":
        case.sockets.drained()
        check(not case.input.port.clipboard(), "A previous address remained on the clipboard")
        traffic(case.lab, case.expected)
        return recovery.receipts(case, ctx, pages=3)
    check(phase == "stopped", "Unknown browser operation")
    return recovery.stopped(case)
