"""AppKit and Quartz observations. Never grant TCC permissions or edit user defaults."""
from __future__ import annotations

import subprocess
import time

from .package import check

CODES = {"a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8,
         "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17,
         "=": 24, "0": 29, "-": 27, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34,
         "p": 35, "Enter": 36, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, "Tab": 48,
         " ": 49, "BackSpace": 51, "Escape": 53, "F12": 111, "Right": 124, "Down": 125}

KEYBOARD = r"""
import Carbon
func currentID(_ source:TISInputSource) -> String {
    let value = TISGetInputSourceProperty(source,kTISPropertyInputSourceID)!
    return Unmanaged<CFString>.fromOpaque(value).takeUnretainedValue() as String
}
let before = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
if CommandLine.arguments.count == 1 { print(currentID(before)); exit(0) }
let requested = CommandLine.arguments[1]
let filters = [kTISPropertyInputSourceID as String: requested] as CFDictionary
let list = TISCreateInputSourceList(filters, false).takeRetainedValue() as NSArray
if list.count != 1 { exit(2) }
let target = list.firstObject as! TISInputSource
if TISSelectInputSource(target) != noErr { exit(3) }
"""


class Backend:
    def __init__(self):
        import AppKit
        import Quartz as Q
        from .lab_access import hosted
        check(hosted() and Q.CGPreflightScreenCaptureAccess() and Q.CGPreflightPostEventAccess(),
              "The runner must already permit desktop capture and accessibility input")
        self.ns, self.cg = AppKit, Q

    def close(self):
        pass

    def rows(self):
        q = self.cg
        return [r for r in q.CGWindowListCopyWindowInfo(
            q.kCGWindowListOptionOnScreenOnly | q.kCGWindowListExcludeDesktopElements, q.kCGNullWindowID)
                if r[q.kCGWindowLayer] == 0 and r[q.kCGWindowAlpha] > 0]

    def windows(self):
        q = self.cg
        return [(int(r[q.kCGWindowNumber]), int(r[q.kCGWindowOwnerPID]), str(r.get(q.kCGWindowName, "")))
                for r in self.rows()]

    def foreground(self):
        app = self.ns.NSWorkspace.sharedWorkspace().frontmostApplication()
        return next((wid for wid, pid, _ in self.windows() if pid == app.processIdentifier()), 0)

    def activate(self, window):
        app = self.ns.NSRunningApplication.runningApplicationWithProcessIdentifier_(window.pid)
        check(app and app.activateWithOptions_(self.ns.NSApplicationActivateIgnoringOtherApps),
              "AppKit did not grant focus to the target application")

    def rect(self, window):
        q = self.cg
        bounds = next(row[q.kCGWindowBounds] for row in self.rows()
                      if row[q.kCGWindowNumber] == window.handle and row[q.kCGWindowOwnerPID] == window.pid)
        return tuple(round(bounds[k]) for k in ("X", "Y", "Width", "Height"))

    def key(self, combo):
        q = self.cg
        flags = {"Meta": q.kCGEventFlagMaskCommand, "Alt": q.kCGEventFlagMaskAlternate,
                 "Shift": q.kCGEventFlagMaskShift, "Control": q.kCGEventFlagMaskControl}
        for down in (True, False):
            event = q.CGEventCreateKeyboardEvent(None, CODES[combo[-1]], down)
            q.CGEventSetFlags(event, sum(flags[k] for k in combo[:-1]))
            q.CGEventPost(q.kCGHIDEventTap, event)

    def click(self, window, x, y, button):
        q = self.cg
        q.CGEventPost(q.kCGHIDEventTap, q.CGEventCreateMouseEvent(
            None, q.kCGEventMouseMoved, (x, y), q.kCGMouseButtonLeft))
        time.sleep(.08)
        check(self.foreground() == window.handle, "AppKit focus changed before click")
        if button is None:
            return
        if button in (4, 5):
            event = q.CGEventCreateScrollWheelEvent(None, q.kCGScrollEventUnitLine, 1, 4 if button == 4 else -4)
            q.CGEventPost(q.kCGHIDEventTap, event)
            return
        buttons = {1: (q.kCGEventLeftMouseDown, q.kCGEventLeftMouseUp, q.kCGMouseButtonLeft),
                   3: (q.kCGEventRightMouseDown, q.kCGEventRightMouseUp, q.kCGMouseButtonRight)}
        down, up, code = buttons[button]
        for kind in (down, up):
            event = q.CGEventCreateMouseEvent(None, kind, (x, y), code)
            q.CGEventSetIntegerValueField(event, q.kCGMouseEventClickState, 1)
            q.CGEventPost(q.kCGHIDEventTap, event)

    def ime(self, window, send):
        def select(*args):
            result = subprocess.run(["swift", "-", *args], input=KEYBOARD, stdout=subprocess.PIPE, text=True, timeout=25)
            check(result.returncode == 0, "The required macOS input source is not installed")
            return result.stdout.strip()
        previous = select()
        check(previous, "Missing the previous system input source")
        try:
            select("com.apple.keylayout.ABC")
            send("x")
            select("com.apple.inputmethod.SCIM.ITABC")
            for key in "nihao ":
                send(key)
                time.sleep(.1)
        finally:
            select(previous)

    def clipboard(self):
        board = self.ns.NSPasteboard.generalPasteboard()
        return str(board.stringForType_(self.ns.NSPasteboardTypeString) or "")

    def clear(self):
        self.ns.NSPasteboard.generalPasteboard().clearContents()

    def capture(self, box):
        from PIL import ImageGrab
        return ImageGrab.grab(bbox=box)
