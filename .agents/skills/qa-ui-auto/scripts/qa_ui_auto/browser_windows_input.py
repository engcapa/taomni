"""Verified Windows QA window activation and browser_site WebView2 input."""

from __future__ import annotations

import ctypes as ct
from ctypes import wintypes as wt
import json
from pathlib import Path
import time

from .steps import StepError
from .browser_windows_target import observe_fixture_anchor, send_pointer_pair
from .fixtures.browser_pages import native_anchor_id


def _point(slot, viewport, target, width, height):
    if min(width, height, viewport["width"], viewport["height"]) <= 0:
        raise StepError("browser_site_click: invalid Windows viewport")
    x = slot["x"] + target["x"]
    y = slot["y"] + target["y"]
    if not (0 <= x < viewport["width"] and 0 <= y < viewport["height"]):
        raise StepError("browser_site_click: target outside Windows client area")
    return round(x * width / viewport["width"]), round(y * height / viewport["height"])


def _activate(user, hwnd, current_thread):
    """Give the verified QA window focus before any pointer events.

    WebDriver and the application can have different Win32 input queues.
    Keep the temporary attachment scoped to activation, as for native paste.
    """
    if user.GetForegroundWindow() == hwnd:
        return
    # AttachThreadInput fails when the worker has never created its GUI
    # message queue. PM_NOREMOVE initializes it without consuming input.
    message = wt.MSG()
    user.PeekMessageW(ct.byref(message), None, 0, 0, 0)
    if user.IsIconic(hwnd):
        user.ShowWindow(hwnd, 9)  # SW_RESTORE
    target = user.GetWindowThreadProcessId(hwnd, None)
    for _ in range(12):
        foreground = user.GetForegroundWindow()
        if foreground == hwnd:
            return
        owner = user.GetWindowThreadProcessId(foreground, None) if foreground else 0
        attached = []
        try:
            for thread in (owner, target):
                if thread and thread != current_thread and thread not in attached:
                    if user.AttachThreadInput(current_thread, thread, True):
                        attached.append(thread)
            user.BringWindowToTop(hwnd)
            user.SetForegroundWindow(hwnd)
        finally:
            for thread in reversed(attached):
                user.AttachThreadInput(current_thread, thread, False)
        time.sleep(0.1)
    if user.GetForegroundWindow() != hwnd:
        raise StepError("browser_site_click: Windows did not grant foreground to QA")


def _window(user, application, title):
    # WebDriver may leave the owning shell behind another application.
    # Only request activation after checking both title and binary identity.
    windows = []
    callback = ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

    @callback
    def collect(hwnd, _):
        if user.IsWindowVisible(hwnd):
            try:
                windows.append(_owner(user, hwnd, application, title))
            except StepError:
                pass
        return True

    user.EnumWindows(collect, 0)
    if len(windows) != 1:
        raise StepError(f"browser_site_click: expected one owned QA window, found {len(windows)}")
    hwnd, pid = windows[0]
    kernel = ct.WinDLL("kernel32", use_last_error=True)
    kernel.GetCurrentThreadId.restype = wt.DWORD
    _activate(user, hwnd, kernel.GetCurrentThreadId())
    if _owner(user, hwnd, application, title) != (hwnd, pid):
        raise StepError("browser_site_click: QA window ownership changed during activation")
    return hwnd, pid


def _owner(user, hwnd, application, title):
    pid = wt.DWORD()
    user.GetWindowThreadProcessId(hwnd, ct.byref(pid))
    text = ct.create_unicode_buffer(1024)
    user.GetWindowTextW(hwnd, text, len(text))
    if not hwnd or not pid.value or text.value != title:
        raise StepError("browser_site_click: QA window is not in the foreground")
    kernel = ct.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = wt.HANDLE
    process = kernel.OpenProcess(0x1000, False, pid.value)
    if not process:
        raise StepError("browser_site_click: cannot verify the foreground process")
    try:
        path = ct.create_unicode_buffer(32768)
        size = wt.DWORD(len(path))
        if (not kernel.QueryFullProcessImageNameW(wt.HANDLE(process), 0, path, ct.byref(size))
                or Path(path.value).resolve() != Path(application).resolve()):
            raise StepError("browser_site_click: foreground executable is not the QA application")
    finally:
        kernel.CloseHandle(wt.HANDLE(process))
    return hwnd, pid.value


def _verify_hit(user, hwnd, point):
    if user.GetForegroundWindow() != hwnd:
        raise StepError("browser_site_click: foreground changed before input")
    hit = user.WindowFromPoint(point)
    name = ct.create_unicode_buffer(128)
    while hit and hit != hwnd and user.IsChild(hwnd, hit):
        user.GetClassNameW(hit, name, len(name))
        if name.value == "TaomniBrowserHost":
            return hit
        hit = user.GetParent(hit)
    raise StepError("browser_site_click: target is not inside the owned browser child")


def window_api():
    user = ct.WinDLL("user32", use_last_error=True)
    user.GetWindowThreadProcessId.argtypes = [wt.HWND, ct.POINTER(wt.DWORD)]
    user.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
    user.IsWindowVisible.argtypes = [wt.HWND]
    user.SetForegroundWindow.argtypes = [wt.HWND]
    user.PeekMessageW.argtypes = [ct.POINTER(wt.MSG), wt.HWND, wt.UINT, wt.UINT, wt.UINT]
    user.BringWindowToTop.argtypes = [wt.HWND]
    user.IsIconic.argtypes = [wt.HWND]
    user.ShowWindow.argtypes = [wt.HWND, ct.c_int]
    user.GetWindowThreadProcessId.restype = wt.DWORD
    user.AttachThreadInput.argtypes = [wt.DWORD, wt.DWORD, wt.BOOL]
    user.GetParent.argtypes = [wt.HWND]
    user.IsChild.argtypes = [wt.HWND, wt.HWND]
    user.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
    user.GetClientRect.argtypes = [wt.HWND, ct.POINTER(wt.RECT)]
    user.ClientToScreen.argtypes = [wt.HWND, ct.POINTER(wt.POINT)]
    user.GetForegroundWindow.restype = wt.HWND
    user.WindowFromPoint.restype = wt.HWND
    user.WindowFromPoint.argtypes = [wt.POINT]
    user.GetParent.restype = wt.HWND
    return user


def activate_qa_window(session):
    """Activate the current native shell without sending any pointer or key events."""
    from native_pointer_buttons import _native_window

    title = _native_window(session)["title"]
    user = window_api()
    hwnd, _ = _window(user, session.application, title)
    if user.GetForegroundWindow() != hwnd:
        raise StepError("click: QA window lost foreground before input")


def click_site(ctx, title, state, page, target_name, target):
    user = window_api()
    hwnd, pid = _window(user, ctx.session.application, title)
    rect = wt.RECT()
    if not user.GetClientRect(hwnd, ct.byref(rect)):
        raise StepError("browser_site_click: cannot read QA client area")
    x, y = _point(state["slot"], state["viewport"], target, rect.right, rect.bottom)
    point, old = wt.POINT(x, y), wt.POINT()
    if not user.ClientToScreen(hwnd, ct.byref(point)) or not user.GetCursorPos(ct.byref(old)):
        raise StepError("browser_site_click: cannot read Windows screen coordinates")
    receipt = dict(mode="native", transport="Windows OS pointer", window_id=hwnd, pid=pid,
                   page=page, target=target_name, slot=state["slot"], viewport=state["viewport"],
                   evidence_kind="original-os-input-submission", destination_verified_by_this_step=False,
                   root_point={"x": point.x, "y": point.y}, dispatched=False, passed=False)
    try:
        child = _verify_hit(user, hwnd, point)
        # Only the current owned child and the original fixture link are inspected.
        # UIA never invokes a link, mutates the page or substitutes a navigation.
        observed, coords = observe_fixture_anchor(child, native_anchor_id(page, target_name))
        receipt["native_anchor_observation"] = observed
        if coords is not None:
            point = wt.POINT(*coords)
            if _verify_hit(user, hwnd, point) != child:
                raise StepError("browser_site_click: native anchor is outside the original child")
            receipt["root_point"] = {"x": point.x, "y": point.y}
        if not user.SetCursorPos(point.x, point.y):
            raise StepError("browser_site_click: Windows pointer move failed")
        time.sleep(0.08)
        actual = wt.POINT()
        if not user.GetCursorPos(ct.byref(actual)) or (actual.x, actual.y) != (point.x, point.y):
            raise StepError("browser_site_click: pointer moved before input")
        if _verify_hit(user, hwnd, point) != child:
            raise StepError("browser_site_click: original native browser child changed")
        if any(user.GetAsyncKeyState(key) & 0x8000 for key in (1, 2, 4, 16, 17, 18, 91, 92)):
            raise StepError("browser_site_click: mouse button or modifier held")
        send_pointer_pair(user, lambda: _verify_hit(user, hwnd, point) == child, receipt)
        # This is an OS submission receipt, not proof of the destination/operation.
        receipt.update(dispatched=True, passed=True)
        return f"Windows submitted one pointer click for controlled page {page} target {target_name}"
    finally:
        current = wt.POINT()
        if user.GetCursorPos(ct.byref(current)) and (current.x, current.y) == (point.x, point.y):
            user.SetCursorPos(old.x, old.y)
        receipt["finished_at_unix_ms"] = round(time.time() * 1000)
        with (Path(ctx.case_dir) / "browser-site-clicks.jsonl").open("a", encoding="utf8") as stream:
            stream.write(json.dumps(receipt) + "\n")
