"""Physical input on a single observed Core-owned diagnostic question.

A closed operation set, two opt-ins and the originating desktop, OS window
parent, foreground, title, warning text and action labels all have to match.
No decision is sent through a WebView or a browser command.
"""
from __future__ import annotations

import os
import re
import time

from .desktop_input import Window
from .lab_access import SYSTEM_NAME
from .monitor import discover, runtime_roots, until
from .package import check

TITLE = "沙箱已关闭 · 临时诊断窗口"
ACTIONS = {"cancel-start", "cancel-final", "decline", "ordinary", "choose-off", "confirm-off", "expire", "close-parent"}


def authorized(case):
    check(case.number in (6, 7) and os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC") == "1"
          and os.getenv("TAOMNI_QA_BROWSER_COMPAT") == "1" and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC")
          and not case.lab.access.secure, "No isolated diagnostic authorization")


def owner(case, ctx):
    if SYSTEM_NAME not in ("Windows", "Darwin"):
        return case.input.desktop(ctx)
    # Tauri gives the detached WebView the shell document title on both
    # platforms. Bind the native title to the signed module and window label.
    from . import windows_consent
    title = windows_consent.title(ctx.session.execute(windows_consent.OWNER))
    pair = discover(case.package)
    check(pair, "No verified diagnostic application owner")
    current = case.input.select([pair[0]], lambda candidate: candidate == title)
    check(title != "Tao Browser" or case.detached in (None, current.handle), "Changed diagnostic owner")
    if SYSTEM_NAME == "Windows":
        import win32gui
        check(win32gui.GetClassName(current.handle) != "#32770", "Changed diagnostic owner")
    else:
        case.input.port.confirm_owner(current)
    return current


def bind(case, ctx):
    authorized(case)
    case.parent = owner(case, ctx)
    case.arm = time.monotonic()
    case.at_start = len(case.lab.rows)
    case.before = runtime_roots(case.package)
    for handle, pid, title in case.input.port.windows():
        if handle == case.parent.handle or title not in ("Tao Browser", TITLE):
            continue
        if (SYSTEM_NAME in ("Windows", "Darwin") and title == "Tao Browser" and handle == case.detached
                and pid == case.parent.pid):
            if SYSTEM_NAME == "Windows":
                import win32gui
                check(win32gui.GetClassName(handle) != "#32770", "A question replaced the detached owner")
            else:
                detached = Window(handle, pid, title)
                case.input.ensure(detached, focused=False)
                case.input.port.confirm_owner(detached, focused=False)
            continue
        check(False, "A previous question or diagnostic is still open")
    return dict(owned=True, openQuestions=0)


def is_sheet(port, window, parent):
    if window.pid != parent.pid or window.handle == parent.handle:
        return False
    if SYSTEM_NAME == "Linux":
        target = port.x.create_resource_object("window", window.handle)
        owner = target.get_wm_transient_for()
        return owner is not None and owner.id == parent.handle
    if SYSTEM_NAME == "Windows":
        import win32con
        import win32gui
        return (win32gui.GetWindow(window.handle, win32con.GW_OWNER) == parent.handle
                and win32gui.GetClassName(window.handle) == "#32770")
    return SYSTEM_NAME == "Darwin" and port.sheet(window, parent)


def close_parent(port, parent):
    if SYSTEM_NAME == "Linux":
        from Xlib.protocol import event
        owner = port.x.create_resource_object("window", parent.handle)
        delete = port.x.intern_atom("WM_DELETE_WINDOW")
        check(delete in owner.get_wm_protocols(), "Window does not participate in WM_DELETE_WINDOW")
        owner.send_event(event.ClientMessage(window=parent.handle, client_type=port.x.intern_atom("WM_PROTOCOLS"),
                                             data=(32, [delete, 0, 0, 0, 0])))
        port.x.flush()
    elif SYSTEM_NAME == "Windows":
        import win32con
        import win32gui
        win32gui.PostMessage(parent.handle, win32con.WM_CLOSE, 0, 0)
    else:
        _, owner_window = port.target(parent)
        close = port.attribute(owner_window, "AXCloseButton")
        check(close is not None and port.ax.AXUIElementPerformAction(close, "AXPress") == 0,
              "AppKit refused parent close")


def find_button(words, action, fixed=False):
    tokens = [(re.sub("[^a-z]", "", word.lower()), x, y) for word, x, y in words]
    visible = {label for label, _, _ in tokens}
    final = action in {"cancel-final", "confirm-off", "expire", "close-parent"}
    danger = {"disable", "chromium", "sandbox", "temporary", "files", "blank", "trusted", "diagnostics"}
    question = {"start", "browser", "identity", "sandbox", "diagnostics"}
    required = {"cancel", "web", "route", "proxy", "fixed" if fixed else "direct"} | (danger if final else question)
    if not required <= visible:
        return None
    def candidate(label, adjacent):
        hits = [(x, y) for term, x, y in tokens if term == label and all(
                any(word == other and abs(row - y) < 9 and abs(pos - x) < 310 for word, pos, row in tokens)
                for other in adjacent)]
        return max(hits, key=lambda point: point[1]) if hits else None
    if action == "ordinary":
        return candidate("with", ("start", "sandbox"))
    if action == "choose-off":
        return candidate("unsandboxed", ("start", "diagnostics"))
    if action == "confirm-off":
        return candidate("sandbox", ("disable", "session"))
    return candidate("cancel", ())


def answer(case, action, *, fixed=False):
    authorized(case)
    check(action in ACTIONS and case.parent and case.parent.pid == discover(case.package)[0].pid,
          "Unknown action or expired question target")
    device = case.input
    parent = case.parent
    device.ensure(parent, focused=False)
    def locate():
        rows = [Window(h, pid, title) for h, pid, title in device.port.windows()
                if pid == parent.pid and (title == "Tao Browser" or SYSTEM_NAME == "Darwin")
                and h != parent.handle and h == device.port.foreground()]
        return rows[0] if len(rows) == 1 and is_sheet(device.port, rows[0], parent) else None
    dialog = until(locate, "No foreground native question attached to the issuing window", 18)
    device.pinned[dialog.handle] = device.pinned[parent.handle]
    if SYSTEM_NAME == "Windows":
        from . import windows_consent
        point = windows_consent.locate(device, dialog, action, fixed)
    elif SYSTEM_NAME == "Darwin":
        from . import macos_consent
        question = macos_consent.locate(device, dialog, parent, action, fixed)
        point = question.point
    else:
        point = device.text(dialog, find=lambda words: find_button(words, action, fixed))
    check(locate() == dialog and len(case.lab.rows) == case.at_start and runtime_roots(case.package) == case.before,
          "Consent target changed, or a new browser or request preceded confirmation")
    if SYSTEM_NAME == "Darwin":
        macos_consent.confirm(device, dialog, parent, action, fixed, question)
    if action == "close-parent":
        check(case.detached == parent.handle, "Only the disposable detached owner may be closed")
        close_parent(device.port, parent)
    elif action == "expire":
        until(lambda: locate() is None, "The stale decision stayed visible after its deadline", 131, .3)
        check(112 <= time.monotonic() - case.arm < 142, "The native confirmation did not expire on time")
    elif action in {"cancel-start", "cancel-final", "decline"}:
        key = "Escape" if action != "decline" or SYSTEM_NAME == "Darwin" else "Enter"
        device.key(dialog, key)
    else:
        device.button(dialog, *point)
    if action != "choose-off":
        until(lambda: locate() is None, "A duplicate or stuck question survived the decision", 9)
        case.parent = None
    case.answers.append(action)
    return dict(observed=True, owner=True, seenBeforeActivation=True, action=action, fixedProxy=fixed)


def warning(case, blank):
    image = case.input.capture(case.window).convert("RGB")
    width, height = image.size
    bar = image.crop((0, 0, width, min(126, height // 3)))
    red = sum(1 for r, g, b in bar.getdata() if r >= 100 and r > 2*g and r > 2*b)
    if red < width * 5:
        return None
    body = image.crop((width//4, height//3, width*3//4, height*2//3))
    colors = body.getcolors(maxcolors=32)
    if blank and (not colors or max(n for n, _ in colors) < body.width*body.height*.98):
        return None
    return dict(warningPixels=red, blankChecked=blank, title=case.window.title == TITLE)


def type_local(case, key):
    authorized(case)
    check(key in {"diagnostic", "reopened", "recovered"} and case.window.title == TITLE,
          "No permitted diagnostic URL")
    device = case.input
    target = case.lab.bind(key)
    check(target == case.lab.access.origin(secure=False) + "/" + case.lab.token + "/" + key,
          "A diagnostic may enter only the case-owned plain HTTP origin")
    device.focus(case.window)
    # No clipboard or DevTools. Deliver a single fixed destination via the
    # native text field, which is focused only after blank-window admission.
    if SYSTEM_NAME == "Linux":
        from .input_x11 import run
        run("xdotool", "type", "--delay", 14, "--", target)
    elif SYSTEM_NAME == "Windows":
        for letter in target:
            device.ensure(case.window)
            device.port.characters(case.window, letter)
    else:
        q = device.port.cg
        for char in target:
            device.ensure(case.window)
            for down in (True, False):
                event = q.CGEventCreateKeyboardEvent(None, 0, down)
                q.CGEventKeyboardSetUnicodeString(event, 1, char)
                q.CGEventPost(q.kCGHIDEventTap, event)
    device.key(case.window, "Enter")
    return dict(typed=True)
