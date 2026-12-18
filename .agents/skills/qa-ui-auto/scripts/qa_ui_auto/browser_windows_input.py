"""Single Windows pointer action for an owned browser_site WebView2 child."""

from __future__ import annotations

import ctypes as ct
from ctypes import wintypes as wt
import json
from pathlib import Path
import time

from .steps import StepError


def _point(slot, viewport, target, width, height):
    if min(width, height, viewport["width"], viewport["height"]) <= 0:
        raise StepError("browser_site_click: invalid Windows viewport")
    x = slot["x"] + target["x"]
    y = slot["y"] + target["y"]
    if not (0 <= x < viewport["width"] and 0 <= y < viewport["height"]):
        raise StepError("browser_site_click: target outside Windows client area")
    return round(x * width / viewport["width"]), round(y * height / viewport["height"])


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
    if hwnd != user.GetForegroundWindow():
        user.SetForegroundWindow(hwnd)
        time.sleep(0.2)
    if hwnd != user.GetForegroundWindow():
        raise StepError("browser_site_click: Windows did not grant foreground to QA")
    return _owner(user, hwnd, application, title)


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
            return
        hit = user.GetParent(hit)
    raise StepError("browser_site_click: target is not inside the owned browser child")


def click_site(ctx, title, state, page, target_name, target):
    user = ct.WinDLL("user32", use_last_error=True)
    user.GetWindowThreadProcessId.argtypes = [wt.HWND, ct.POINTER(wt.DWORD)]
    user.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
    user.IsWindowVisible.argtypes = [wt.HWND]
    user.SetForegroundWindow.argtypes = [wt.HWND]
    user.GetParent.argtypes = [wt.HWND]
    user.IsChild.argtypes = [wt.HWND, wt.HWND]
    user.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
    user.GetClientRect.argtypes = [wt.HWND, ct.POINTER(wt.RECT)]
    user.ClientToScreen.argtypes = [wt.HWND, ct.POINTER(wt.POINT)]
    user.GetForegroundWindow.restype = wt.HWND
    user.WindowFromPoint.restype = wt.HWND
    user.WindowFromPoint.argtypes = [wt.POINT]
    user.GetParent.restype = wt.HWND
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
                   root_point={"x": point.x, "y": point.y}, dispatched=False, passed=False)
    try:
        _verify_hit(user, hwnd, point)
        if not user.SetCursorPos(point.x, point.y):
            raise StepError("browser_site_click: Windows pointer move failed")
        time.sleep(0.08)
        actual = wt.POINT()
        if not user.GetCursorPos(ct.byref(actual)) or (actual.x, actual.y) != (point.x, point.y):
            raise StepError("browser_site_click: pointer moved before input")
        _verify_hit(user, hwnd, point)
        if any(user.GetAsyncKeyState(key) & 0x8000 for key in (1, 2, 4, 16, 17, 18, 91, 92)):
            raise StepError("browser_site_click: mouse button or modifier held")
        user.mouse_event(0x0002, 0, 0, 0, 0)
        user.mouse_event(0x0004, 0, 0, 0, 0)
        receipt.update(dispatched=True, passed=True)
        return f"Windows pointer clicked controlled page {page} target {target_name}"
    finally:
        current = wt.POINT()
        if user.GetCursorPos(ct.byref(current)) and (current.x, current.y) == (point.x, point.y):
            user.SetCursorPos(old.x, old.y)
        receipt["finished_at_unix_ms"] = round(time.time() * 1000)
        with (Path(ctx.case_dir) / "browser-site-clicks.jsonl").open("a", encoding="utf8") as stream:
            stream.write(json.dumps(receipt) + "\n")
