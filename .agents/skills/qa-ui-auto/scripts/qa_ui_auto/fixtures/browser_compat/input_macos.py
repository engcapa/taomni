"""AppKit and Quartz observations. Never grant TCC permissions or edit user defaults."""
from __future__ import annotations

import subprocess
import time

from .monitor import until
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
        import ApplicationServices
        import Quartz as Q
        from .lab_access import hosted
        check(hosted() and Q.CGPreflightScreenCaptureAccess() and Q.CGPreflightPostEventAccess(),
              "The runner must already permit desktop capture and accessibility input")
        self.ns, self.cg, self.ax = AppKit, Q, ApplicationServices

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
        # This Python worker has no AppKit event loop. NSWorkspace only
        # refreshes its active-app cache across run loop turns.
        self.ns.NSRunLoop.currentRunLoop().runUntilDate_(self.ns.NSDate.dateWithTimeIntervalSinceNow_(.005))
        app = self.ns.NSWorkspace.sharedWorkspace().frontmostApplication()
        if not app:
            return 0
        return next((wid for wid, pid, _ in self.windows() if pid == app.processIdentifier()), 0)

    def attribute(self, element, key):
        error, value = self.ax.AXUIElementCopyAttributeValue(element, key, None)
        return value if error == 0 else None

    def bounds(self, element, pid):
        ax = self.ax
        if element is None or ax.AXUIElementGetPid(element, None) != (0, pid):
            return None
        bounds = []
        for key, kind in [("AXPosition", ax.kAXValueTypeCGPoint), ("AXSize", ax.kAXValueTypeCGSize)]:
            value = self.attribute(element, key)
            if value is None:
                return None
            ok, pair = ax.AXValueGetValue(value, kind, None)
            if not ok:
                return None
            bounds.extend(round(x) for x in pair)
        return tuple(bounds)

    def matches(self, element, window):
        return self.bounds(element, window.pid) == self.rect(window)

    def target(self, window):
        check(self.ax.AXIsProcessTrusted(), "No pre-existing macOS accessibility authorization")
        same = [h for h, pid, title in self.windows() if (pid, title) == (window.pid, window.title)]
        check(window.title and same == [window.handle], "Changed or ambiguous Quartz window")
        app = self.ax.AXUIElementCreateApplication(window.pid)
        check(app and self.ax.AXUIElementGetPid(app, None) == (0, window.pid), "Missing AppKit application")
        candidates = [w for w in self.attribute(app, "AXWindows") or []
                      if self.attribute(w, "AXTitle") == window.title]
        check(len(candidates) == 1 and self.attribute(candidates[0], "AXRole") == "AXWindow"
              and self.matches(candidates[0], window), "AppKit and Quartz disagree on the native owner")
        return app, candidates[0]

    def sheets(self, target):
        # A sheet is a direct AXSheet child of the owning AXWindow. AppKit
        # doesn't guarantee an AXSheets collection on every AX provider.
        children = self.attribute(target, "AXChildren")
        check(children is not None and len(children) <= 256, "Missing AppKit ownership tree")
        sheets = []
        for child in children:
            role = self.attribute(child, "AXRole")
            check(role, "Cannot identify AppKit window child")
            if role == "AXSheet":
                check(self.attribute(child, "AXParent") == target, "Changed AppKit sheet parent")
                sheets.append(child)
        declared = self.attribute(target, "AXSheets")
        check(declared is None or list(declared) == sheets, "Conflicting AppKit sheet ownership")
        return sheets

    def confirm_owner(self, window, *, focused=True):
        app, target = self.target(window)
        check(not self.sheets(target), "Diagnostic owner already has a sheet")
        if focused:
            check(self.attribute(app, "AXFocusedWindow") == target and self.foreground() == window.handle,
                  "Accessibility and Quartz disagree on the focused owner")

    def sheet(self, window, parent):
        _, target = self.target(parent)
        sheets = self.sheets(target)
        return len(sheets) == 1 and self.matches(sheets[0], window) and self.foreground() == window.handle

    def activate(self, window):
        application, target = self.target(window)
        app = self.ns.NSRunningApplication.runningApplicationWithProcessIdentifier_(window.pid)
        check(app and app.activateWithOptions_(self.ns.NSApplicationActivateIgnoringOtherApps),
              "AppKit did not grant focus to the target application")
        # Activating a process alone can leave its other window in front.
        # Raise only the previously matched, owned accessibility element.
        check(self.ax.AXUIElementPerformAction(target, "AXRaise") == 0,
              "Accessibility refused to raise the verified window")
        until(lambda: self.foreground() == window.handle
              and self.attribute(application, "AXFocusedWindow") == target,
              "Accessibility and Quartz did not confirm the raised window", 3)
        check(self.target(window) == (application, target), "The raised macOS window was replaced")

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
