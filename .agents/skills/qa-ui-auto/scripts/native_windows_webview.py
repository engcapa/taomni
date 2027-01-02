"""Bind a broker-launched WebView2 to this app's HWND and EdgeDriver connection.

Only the existing, run-owned local WebDriver session is observed. No new
connections, debugging commands, process arguments, cookies or browser URLs.
"""
from __future__ import annotations

import ctypes
from ctypes import wintypes
from dataclasses import dataclass
from pathlib import Path
import re

from native_windows_tcp import windows_listeners

IMAGE = "msedgewebview2.exe"
LOOPBACK = {"127.0.0.1", "::1"}


def session_port(report_root: Path) -> int:
    # EdgeDriver's --remote-debugging-port=0 writes a fresh endpoint under
    # the isolated shell. The second line is a private URL: never read it.
    from native_build import QA_APP_ID
    profile = report_root / "native-appdata" / QA_APP_ID / "webview" / "EBWebView"
    marker = profile / "DevToolsActivePort"
    if (not marker.is_file() or marker.resolve(strict=True) != marker
            or marker.stat().st_nlink != 1 or not 2 <= marker.stat().st_size <= 1024):
        raise RuntimeError("Missing the isolated WebView2 session port")
    with marker.open("rb", buffering=0) as stream:
        first = stream.readline(8)
    if not re.fullmatch(rb"[1-9][0-9]{0,4}\r?\n", first) or not 1024 <= int(first) <= 65535:
        raise RuntimeError("Invalid isolated WebView2 session port")
    return int(first)


def listener(port):
    endpoints = windows_listeners((port,))
    owners = {entry["OwningProcess"] for entry in endpoints}
    if (len(owners) != 1 or any(type(pid) is not int or pid <= 0 for pid in owners)
            or any(entry["LocalPort"] != port or entry["LocalAddress"] not in LOOPBACK for entry in endpoints)):
        raise RuntimeError("Cannot identify one private WebView2 session listener")
    return owners.pop()


def established(pid):
    import psutil
    return {(row.laddr.ip, row.laddr.port, row.raddr.ip, row.raddr.port)
            for row in psutil.Process(pid).net_connections(kind="tcp")
            if row.status == psutil.CONN_ESTABLISHED and row.laddr and row.raddr
            and row.laddr.ip in LOOPBACK and row.raddr.ip in LOOPBACK}


def controller_window(application, browser):
    """Wry supplies a parent HWND to CreateCoreWebView2ControllerWithOptions."""
    user = ctypes.WinDLL("user32", use_last_error=True, winmode=0x800)
    handle, param, ok, pid = wintypes.HWND, wintypes.LPARAM, wintypes.BOOL, wintypes.DWORD
    each = ctypes.WINFUNCTYPE(ok, handle, param)
    for name, args, result in (
            ("EnumWindows", [each, param], ok),
            ("EnumChildWindows", [handle, each, param], ok),
            ("GetWindowThreadProcessId", [handle, ctypes.POINTER(pid)], pid),
            ("GetAncestor", [handle, wintypes.UINT], handle)):
        api = getattr(user, name)
        api.argtypes, api.restype = args, result

    def owner(window):
        value = pid()
        return value.value if user.GetWindowThreadProcessId(window, ctypes.byref(value)) else 0

    windows = []
    @each
    def top(window, _):
        if owner(window) == application:
            windows.append(window)
        return True

    children = []
    @each
    def child(window, _):
        if owner(window) == browser:
            children.append(window)
        return True

    if not user.EnumWindows(top, 0):
        raise ctypes.WinError(ctypes.get_last_error())
    for window in windows:
        user.EnumChildWindows(window, child, 0)
    return any(owner(view) == browser and (root := user.GetAncestor(view, 2)) in windows
               and owner(root) == application for view in children)


@dataclass(frozen=True)
class HostedRoot:
    report_root: Path
    port: int
    app: object
    adapter: object
    browser: object
    parent: int

    def verify(self, rows):
        pid = self.browser.pid
        if (any(p.exit_code(0) is not None for p in (self.app, self.adapter, self.browser))
                or [(ppid, name.casefold()) for candidate, ppid, name in rows if candidate == pid]
                != [(self.parent, IMAGE)]):
            raise RuntimeError("WebView2 hosting process changed during observation")
        if session_port(self.report_root) != self.port or listener(self.port) != pid:
            raise RuntimeError("The isolated WebView2 endpoint changed during observation")
        # Match both OS socket records for the existing driver session.
        client = established(self.adapter.pid)
        server = established(pid)
        if not any(remote_port == self.port and (remote, remote_port, local, port) in server
                   for local, port, remote, remote_port in client):
            raise RuntimeError("No matching EdgeDriver connection to the isolated WebView2 runtime")
        if not controller_window(self.app.pid, pid):
            raise RuntimeError("The WebView2 controller is not hosted by the verified application window")


def capture_hosted(report_root, app, adapter, rows, open_process):
    if adapter.image.name.casefold() != "msedgedriver.exe" or app.image.name.casefold() != "taomni.exe":
        raise RuntimeError("The WebView2 owner requires the exact QA application and EdgeDriver")
    directory = report_root.resolve(strict=True)
    port = session_port(directory)
    pid = listener(port)
    matches = [(parent, name.casefold()) for candidate, parent, name in rows if candidate == pid]
    if (len(matches) != 1 or matches[0][1] != IMAGE or pid in (app.pid, adapter.pid)
            or matches[0][0] in (app.pid, pid)):
        raise RuntimeError("The isolated endpoint does not identify a distinct brokered WebView2 root")
    browser = open_process(pid, "WebView2 browser root")
    try:
        image = browser.image
        if (browser.created < app.created or not image.is_absolute() or image.name.casefold() != IMAGE
                or image.parent.parent.name.casefold() != "application"
                or image.parent.parent.parent.name.casefold() != "edgewebview"
                or not re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", image.parent.name)):
            raise RuntimeError("The brokered WebView2 image or creation order is invalid")
        witness = HostedRoot(directory, port, app, adapter, browser, matches[0][0])
        witness.verify(rows)
        return witness
    except BaseException:
        browser.close()
        raise
