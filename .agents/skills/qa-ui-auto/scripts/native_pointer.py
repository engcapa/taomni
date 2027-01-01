"""Resolve a stable, hit-testable viewport point before native pointer input."""
import math
import os
import platform
import time
from contextlib import suppress
from typing import Callable, Protocol

from native_pointer_buttons import (
    ButtonSession, click_x11_button, prepare_x11_button_target, require_x11_button_input,
)
from native_webdriver_transport import WebDriverError

MOUSE_SOURCE = "mouse"
# A preparation round must be able to finish a stability window (0.3 s) plus
# both WebDriver probes; anything shorter can only misreport a settled target.
MIN_PREPARATION_ROUND = 1.0


class ClickSession(ButtonSession, Protocol):
    MODIFIER_MAP: dict[str, str]

    def find(self, selector: str, timeout: float = 10.0, *, interactive: bool = False) -> str: ...


def pointer_button_click(session: ClickSession, selector: str, button: int,
                         modifiers: list[str] | None = None, *, data_home: str | None = None,
                         prepare_target: Callable[..., dict],
                         is_stale: Callable[[BaseException], bool]) -> str:
    """Own preparation separately from the single, never-replayed click."""
    modifier_values = []
    for name in modifiers or []:
        if name not in session.MODIFIER_MAP:
            raise WebDriverError(f"pointer_button_click: unknown modifier {name!r}")
        modifier_values.append(session.MODIFIER_MAP[name])
    linux_button = platform.system() == "Linux" and button in (1, 2)
    wayland_button = (linux_button and os.environ.get("GDK_BACKEND", "").split(",")[0] == "wayland"
                      and bool(os.environ.get("QA_WAYLAND_INPUT_SOCKET")))
    if wayland_button:
        if modifiers or not data_home:
            raise WebDriverError("Wayland buttons require an isolated profile and no modifiers")
        from native_wayland_button import prepare_wayland_button, click_wayland_button
    elif linux_button:
        require_x11_button_input(modifiers or [])
    for attempt in range(3):
        element = session.find(selector, interactive=True)
        origin = {"element-6066-11e4-a52e-4f735466cecf": element}
        try:
            session.request("POST", session.endpoint("/execute/sync"), {
                "script": "arguments[0].scrollIntoView({block:'nearest', inline:'nearest', behavior:'instant'});",
                "args": [origin],
            })
            if wayland_button:
                target = prepare_wayland_button(session, origin, data_home, button, prepare_pointer_target)
            elif linux_button:
                target = prepare_x11_button_target(session, origin, data_home=data_home,
                    allow_alternate=button == 2, prepare_target=prepare_target)
            else:
                point = prepare_target(session, origin, allow_alternate=button == 2)
        except WebDriverError as error:
            if is_stale(error) and attempt < 2:
                time.sleep(0.3)
                continue
            raise
        # Input dispatch is deliberately outside the stale-preparation retry.
        if wayland_button:
            return click_wayland_button(session, target, button, selector)
        if linux_button:
            observation = click_x11_button(session, target, button, selector=selector)
            return f"pointer button {button} clicked {selector} via {observation['transport']}"
        pointer_core = [
            {"type": "pointerMove", "duration": 0, "origin": "viewport", **point},
            {"type": "pointerDown", "button": button},
            {"type": "pointerUp", "button": button},
        ]
        actions = []
        if modifier_values:
            actions.append({"type": "key", "id": "click-keyboard", "actions":
                [{"type": "keyDown", "value": value} for value in modifier_values]
                + [{"type": "pause", "duration": 0} for _ in pointer_core]
                + [{"type": "keyUp", "value": value} for value in reversed(modifier_values)]})
        actions.append({"type": "pointer", "id": MOUSE_SOURCE,
            "parameters": {"pointerType": "mouse"},
            "actions": [{"type": "pause", "duration": 0} for _ in modifier_values]
                + pointer_core + [{"type": "pause", "duration": 0} for _ in modifier_values]})
        try:
            session.request("POST", session.endpoint("/actions"), {"actions": actions})
        finally:
            with suppress(WebDriverError):
                session.request("DELETE", session.endpoint("/actions"))
        return f"pointer button {button} clicked {selector}"
    raise WebDriverError(f"pointer button {button} click failed: {selector}")


def click_viewport_point(session, x: int, y: int, *, move_ms: int = 0,
                         hold_ms: int = 0) -> None:
    """Use the same physical mouse source as locator clicks, and always release.

    A separate source for a remote canvas leaves two W3C mouse positions when
    the next action operates the local toolbar. Keep one source across that
    boundary; never replay an ambiguous input failure.
    """
    actions = [{"type": "pointerMove", "duration": move_ms,
                "x": x, "y": y, "origin": "viewport"},
               {"type": "pointerDown", "button": 0}]
    if hold_ms:
        actions.append({"type": "pause", "duration": hold_ms})
    actions.append({"type": "pointerUp", "button": 0})
    try:
        session.request("POST", session.endpoint("/actions"), {"actions": [{
            "type": "pointer", "id": MOUSE_SOURCE,
            "parameters": {"pointerType": "mouse"}, "actions": actions,
        }]})
    finally:
        with suppress(WebDriverError):
            session.request("DELETE", session.endpoint("/actions"))


TARGET_GEOMETRY = r"""
const el = arguments[0];
if (!el?.isConnected) throw new Error('stale element reference');
const r = el.getBoundingClientRect();
const allowAlternate = arguments[1];
const probe = r => {
  const left = Math.max(0, r.left), right = Math.min(innerWidth, r.right);
  const top = Math.max(0, r.top), bottom = Math.min(innerHeight, r.bottom);
  const x = Math.floor((left + right) / 2), y = Math.floor((top + bottom) / 2);
  const points = [[x, y]];
  if (allowAlternate && right > left && bottom > top) {
    // A context menu may intentionally stay open while applying terminal
    // appearance settings. Right-click another visible part of that same
    // container to reopen it; never click through a covering sibling/portal.
    const inset = Math.min(8, (right - left) / 4, (bottom - top) / 4);
    const l = Math.ceil(left + inset), rr = Math.floor(right - inset);
    const t = Math.ceil(top + inset), b = Math.floor(bottom - inset);
    points.push([l,y], [rr,y], [x,t], [x,b], [l,t], [rr,t], [l,b], [rr,b]);
  }
  for (const [px, py] of points) {
    const hit = document.elementFromPoint(px, py);
    if (right > left && bottom > top && !!hit && el.contains(hit)) {
      return {x: px, y: py, width: r.width, height: r.height, ready: true};
    }
  }
  return {x, y, width: r.width, height: r.height, ready: false,
    outside: right <= left || bottom <= top};
};
const original = probe(r);
if (original.ready) return original;
// Inline links can wrap across lines. Their union's center may hit the line
// gap; use an actual fragment while retaining the same element hit test.
const fragments = Array.from(el.getClientRects?.() || []);
if (fragments.length > 1) {
  for (const fragment of fragments) {
    const point = probe(fragment);
    if (point.ready) return point;
  }
}
if (!el.closest('dialog:modal')) return original;
// WKWebView can report a top-layer dialog's rect divided by an ancestor's
// CSS zoom, while elementFromPoint uses viewport coordinates. Correct only
// that geometry and still require the original element to pass the hit test.
let zoom = 1;
for (let node = el; node; node = node.parentElement) {
  zoom *= Number.parseFloat(getComputedStyle(node).zoom) || 1;
}
if (zoom !== 1 && Number.isFinite(zoom) && zoom > 0) {
  const corrected = probe({left:r.left*zoom, right:r.right*zoom,
    top:r.top*zoom, bottom:r.bottom*zoom, width:r.width*zoom, height:r.height*zoom});
  if (corrected.ready) return corrected;
}
return original;
"""


def prepare_pointer_target(session, origin: dict, timeout: float = 5.0,
                           *, allow_alternate: bool = False) -> dict:
    """Wait for a stable viewport interval; never activate or replay input.

    Element-origin actions leave geometry resolution to the driver. Resolve
    against the current viewport explicitly so a row changing after a save
    must first settle and pass the same DOM hit test as a physical pointer.
    The caller still sends trusted W3C input, and assertions remain unchanged.
    """
    end = time.monotonic() + timeout
    previous = None
    stable_since = None
    last = None
    samples = []
    centered_geometry = None
    while True:
        if session.deadline:
            session.deadline.remaining()
        last = session.request("POST", session.endpoint("/execute/sync"), {
            "script": TARGET_GEOMETRY, "args": [origin, allow_alternate],
        })
        if (not isinstance(last, dict) or not isinstance(last.get("ready"), bool)
                or any(isinstance(last.get(k), bool) or not isinstance(last.get(k), (int, float))
                       or not math.isfinite(last[k]) for k in ("x", "y", "width", "height"))):
            raise WebDriverError("invalid native pointer target geometry")
        # WebKit can alternate fractional layout dimensions while the physical
        # pointer point stays unchanged. Compare dimensions at pixel precision;
        # movement, coverage and meaningful resizing must still settle.
        current = tuple(round(last[k]) for k in ("x", "y", "width", "height")) if last["ready"] else None
        samples.append(last)
        samples = samples[-6:]
        now = time.monotonic()
        if current is not None and current == previous:
            # WebKit search scrolling can pause for more than one sample
            # before the next layout/compositor update. A sustained interval
            # prevents sending trusted input to an earlier viewport position.
            if stable_since is not None and now - stable_since >= 0.3:
                return {"x": int(last["x"]), "y": int(last["y"])}
        else:
            stable_since = now if current is not None else None
        previous = current
        geometry = tuple(round(last[k]) for k in ("x", "y", "width", "height"))
        if not last["ready"] and (last.get("outside") is True or geometry != centered_geometry):
            # Nearest alignment can leave a control behind a sticky header or
            # a clipping ancestor despite being inside the viewport. Center
            # each newly clipped geometry, then require the same hit test.
            # A delayed search scroll may undo the first preparation without
            # moving outside the WebView. A stationary overlay still fails.
            centered_geometry = geometry
            session.request("POST", session.endpoint("/execute/sync"), {
                "script": "arguments[0].scrollIntoView({block:'center', inline:'center', behavior:'instant'});",
                "args": [origin],
            })
        remaining = end - time.monotonic()
        if remaining <= 0:
            raise WebDriverError(f"native pointer target did not become stable and hit-testable: {last}; recent geometry: {samples}")
        if session.deadline:
            remaining = min(remaining, session.deadline.remaining())
        # Avoid an extra 50 ms tick when the stability deadline falls between probes.
        if current is not None and stable_since is not None:
            remaining = min(remaining, max(0.0, stable_since + 0.3 - now))
        time.sleep(min(0.05, remaining))


def prepare_click_target(session, origin: dict, timeout: float = 12.0,
                         *, allow_alternate: bool = False) -> dict:
    """Check geometry again after the driver has moved the physical pointer.

    WebKit's compositor can advance a pending search scroll during W3C input,
    even after DOM geometry appeared stable. Hover is safe to repeat; button
    input is never sent until that round trip still points at the same target.

    Each round needs a full stability window plus two WebDriver probes. A
    contended hosted runner can spend several seconds on those probes alone, so
    the budget is wide enough to observe the real settled state instead of
    reporting a false instability; only a genuinely moving or covered target
    consumes the whole window.
    """
    end = time.monotonic() + timeout
    last = None
    while True:
        remaining = end - time.monotonic()
        if session.deadline:
            remaining = min(remaining, session.deadline.remaining())
        if remaining < MIN_PREPARATION_ROUND:
            # A round that starts this late cannot finish a stability window,
            # so its "not stable" error would misreport a settled target.
            raise WebDriverError(
                "native click target moved during pointer preparation: "
                f"last geometry {last}")
        point = prepare_pointer_target(session, origin, remaining,
                                       allow_alternate=allow_alternate)
        session.request("POST", session.endpoint("/actions"), {"actions": [{
            "type": "pointer", "id": MOUSE_SOURCE,
            "parameters": {"pointerType": "mouse"}, "actions": [{
                "type": "pointerMove", "duration": 0, "origin": "viewport", **point,
            }],
        }]})
        current = session.request("POST", session.endpoint("/execute/sync"), {
            "script": TARGET_GEOMETRY, "args": [origin, allow_alternate],
        })
        if (isinstance(current, dict) and current.get("ready") is True
                and current.get("x") == point["x"] and current.get("y") == point["y"]):
            return point
        last = current
