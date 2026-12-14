"""Send input to the installed Craft canvas and leave validation to UI and file checks."""
from contextlib import suppress
import json
import platform
import time

from .craft_menu_input import SELECTOR
from .steps import StepError


def point(ctx, args):
    if not isinstance(args, dict) or set(args) - {"x", "y", "action"}:
        raise StepError("craft_canvas_point expects x, y and an optional pointer action")
    x, y = args.get("x"), args.get("y")
    action = args.get("action", "click")
    if not isinstance(x, int) or not isinstance(y, int) or action not in {"click", "double", "hover"}:
        raise StepError("craft_canvas_point requires integer coordinates and click, double or hover")
    if getattr(ctx, "dry_run", False):
        return "dry-run Craft canvas pointer"

    session = ctx.session
    target = session.execute(f"""
        const frame = [...document.querySelectorAll({json.dumps(SELECTOR)})]
            .find(el => el.getClientRects().length > 0);
        if (!frame || frame.getAttribute("sandbox") !== "allow-scripts") return null;
        const box = frame.getBoundingClientRect();
        const x = {x} < 0 ? box.width + {x} : {x};
        const y = {y} < 0 ? box.height + {y} : {y};
        const px = Math.round(box.left + x), py = Math.round(box.top + y);
        return document.elementFromPoint(px, py) === frame ? {{x, y, px, py}} : null;
        """)
    if not target:
        raise StepError(f"Craft pointer could not hit the visible frame at ({x}, {y})")
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        OfficeWindow(ctx, SELECTOR).input(target["x"], target["y"], action)
    else:
        from native_pointer import MOUSE_SOURCE
        from native_webdriver_transport import WebDriverError
        events = [{"type": "pointerMove", "origin": "viewport", "duration": 80,
                   "x": target["px"], "y": target["py"]}]
        click = [{"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0}]
        if action != "hover":
            events.extend(click)
        if action == "double":
            events.extend([{"type": "pause", "duration": 45}, *click])
        try:
            session.request("POST", session.endpoint("/actions"), {"actions": [{
                "type": "pointer", "id": MOUSE_SOURCE, "parameters": {"pointerType": "mouse"},
                "actions": events,
            }]})
        finally:
            with suppress(WebDriverError):
                session.request("DELETE", session.endpoint("/actions"))
        time.sleep(0.3)
    return f"{action} at Craft frame position ({x}, {y})"


def paste(ctx, text):
    if not isinstance(text, str) or not text:
        raise StepError("craft_canvas_paste expects non-empty text")
    if getattr(ctx, "dry_run", False):
        return "dry-run Craft canvas paste"
    from . import host_clipboard, native_paste

    # The WebView may read the clipboard after the OS has delivered the shortcut.
    host_clipboard.set_text(text)
    if host_clipboard.get_text() != text:
        raise StepError("Craft canvas paste: OS clipboard read-back differs from the requested text")
    result = native_paste.run(ctx, {"selector": SELECTOR})
    if platform.system() == "Darwin":
        # System Events acknowledges Cmd+V before WKWebView processes the
        # paste. Match OfficeWindow.input's settling time before another key
        # can move focus or dismiss the dialog.
        time.sleep(0.3)
    return result


def keys(ctx, args):
    if not isinstance(args, dict) or set(args) - {"keys", "macos_keys"}:
        raise StepError("craft_canvas_keys expects keys and optional macos_keys")
    chords = args.get("macos_keys", args.get("keys")) if platform.system() == "Darwin" else args.get("keys")
    if not isinstance(chords, list) or not chords or not all(isinstance(key, str) and key for key in chords):
        raise StepError("craft_canvas_keys requires one or more key chords")
    if getattr(ctx, "dry_run", False):
        return "dry-run Craft canvas keys"

    session = ctx.session
    if not session.execute(f"return document.activeElement?.matches({json.dumps(SELECTOR)})"):
        raise StepError("The Craft canvas does not own keyboard focus")
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        OfficeWindow(ctx, SELECTOR).input(1, 1, "keys", chords=chords)
    else:
        session.activate_linux_window()
        for chord in chords:
            session.press_combo(chord)
            time.sleep(0.15)
    return f"Sent {len(chords)} key chords to the focused Craft canvas"
