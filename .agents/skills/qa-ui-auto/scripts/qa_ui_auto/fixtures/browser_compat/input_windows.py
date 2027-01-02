"""Win32 client ownership, foreground SendInput and the installed system IME."""
from __future__ import annotations

import ctypes as ct
from ctypes import wintypes as wt
import time

from ...browser_cef_windows_input import GuiInfo, Key
from ...browser_windows_input import window_api, _activate
from ...browser_windows_target import NativeInput
from .monitor import until
from .package import check

KEYS = {"Control": 0x11, "Alt": 0x12, "Shift": 0x10, "Enter": 13, "Escape": 27,
        "F12": 0x7B, "F4": 0x73, "Tab": 9, "BackSpace": 8, "Down": 0x28, "Right": 0x27,
        "[": 0xDB, "]": 0xDD, "=": 0xBB, "-": 0xBD, " ": 32}


class Backend:
    def __init__(self):
        from .lab_access import hosted
        check(hosted(), "Win32 input requires the disposable runner desktop")
        user = self.api = window_api()
        user.GetKeyboardLayout.argtypes = [wt.DWORD]
        user.GetKeyboardLayout.restype = wt.HANDLE
        user.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
        user.GetGUIThreadInfo.argtypes = [wt.DWORD, ct.POINTER(GuiInfo)]
        user.GetAncestor.argtypes = [wt.HWND, wt.UINT]
        user.GetAncestor.restype = wt.HWND

    def windows(self):
        import win32gui
        import win32process
        results = []
        def collect(hwnd, _):
            if win32gui.IsWindowVisible(hwnd) and not win32gui.IsIconic(hwnd):
                _, pid = win32process.GetWindowThreadProcessId(hwnd)
                results.append((hwnd, pid, win32gui.GetWindowText(hwnd)))
            return True
        win32gui.EnumWindows(collect, None)
        return results

    def close(self):
        pass

    def foreground(self):
        return self.api.GetForegroundWindow()

    def activate(self, window):
        _activate(self.api, window.handle, ct.WinDLL("kernel32").GetCurrentThreadId())

    def rect(self, window):
        origin, box = wt.POINT(), wt.RECT()
        check(self.api.GetClientRect(window.handle, ct.byref(box)) and
              self.api.ClientToScreen(window.handle, ct.byref(origin)), "Lost the client rectangle")
        return origin.x, origin.y, box.right, box.bottom

    def key(self, combo):
        self.send_keys([KEYS[k] if k in KEYS else ord(k.upper()) for k in combo])

    def characters(self, window, letter):
        check(self.foreground() == window.handle and len(letter) == 1, "Diagnostic text field lost focus")
        code = self.api.VkKeyScanW(ord(letter))
        check(code >= 0 and (code >> 8) in (0, 1), "Expected the controlled US input layout")
        self.send_keys(([KEYS["Shift"]] if code >> 8 else []) + [code & 255])

    def send_keys(self, keys):
        count = 2 * len(keys)
        records = (NativeInput * count)()
        for i, code in enumerate(keys + list(reversed(keys))):
            records[i].kind = 1
            key = Key(code, 0, 2 if i >= len(keys) else 0, 0, 0)
            ct.memmove(ct.byref(records[i].mouse), ct.byref(key), ct.sizeof(Key))
        sent = self.api.SendInput(count, records, ct.sizeof(NativeInput))
        if 0 < sent < count:
            remaining = min(sent, count - sent)
            releases = (NativeInput * remaining)(*records[count-remaining:])
            self.api.SendInput(remaining, releases, ct.sizeof(NativeInput))
        check(sent == count, "Incomplete keyboard chord")

    def click(self, window, x, y, button):
        check(self.api.SetCursorPos(x, y) and self.api.GetAncestor(
            self.api.WindowFromPoint(wt.POINT(x, y)), 2) == window.handle
            and self.foreground() == window.handle, "Mouse hit a different top-level window")
        if button is None:
            return
        flags = {1: (2, 4), 3: (8, 16), 4: (0x800,), 5: (0x800,)}[button]
        records = (NativeInput * len(flags))()
        for row, flag in zip(records, flags):
            row.kind = 0
            row.mouse.flags = flag
            if flag == 0x800:
                row.mouse.data = 120 if button == 4 else 0xFFFFFF88
        count = self.api.SendInput(len(records), records, ct.sizeof(NativeInput))
        if count == 1 and len(records) == 2:
            self.api.SendInput(1, ct.byref(records[1]), ct.sizeof(NativeInput))
        check(count == len(records), "Incomplete pointer delivery")

    def ime(self, window, send):
        user = self.api
        layouts = (wt.HANDLE * 64)()
        langs = {v & 0xffff: v for v in layouts[:user.GetKeyboardLayoutList(64, layouts)]}
        check(0x409 in langs and 0x804 in langs, "Missing installed English or Chinese keyboard")
        def focus():
            info = GuiInfo()
            info.size = ct.sizeof(info)
            check(user.GetGUIThreadInfo(0, ct.byref(info)) and info.focus
                  and user.GetAncestor(info.focus, 2) == window.handle, "Changed IME owner")
            return info.focus
        target = focus()
        thread = user.GetWindowThreadProcessId(target, None)
        before = user.GetKeyboardLayout(thread)
        def choose(layout):
            check(layout and focus() == target, "Lost IME focus")
            if user.GetKeyboardLayout(thread) == layout:
                return
            check(user.PostMessageW(target, 0x50, 0, layout), "Keyboard selection refused")
            until(lambda: user.GetKeyboardLayout(thread) == layout and focus() == target, "IME did not change", 3)
        try:
            choose(langs[0x409])
            send("x")
            choose(langs[0x804])
            time.sleep(.35)
            for key in "nihao ":
                check(focus() == target, "Lost candidate owner")
                send(key)
                time.sleep(.09)
        finally:
            choose(before)

    def clipboard(self):
        import win32clipboard as clip
        clip.OpenClipboard()
        try:
            return clip.GetClipboardData(13) if clip.IsClipboardFormatAvailable(13) else ""
        finally:
            clip.CloseClipboard()

    def clear(self):
        import win32clipboard as clip
        clip.OpenClipboard()
        try:
            clip.EmptyClipboard()
        finally:
            clip.CloseClipboard()

    def capture(self, box):
        from PIL import ImageGrab
        return ImageGrab.grab(bbox=box, all_screens=True)
