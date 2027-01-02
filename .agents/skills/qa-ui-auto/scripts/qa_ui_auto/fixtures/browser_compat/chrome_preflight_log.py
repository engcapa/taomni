"""Reduce the disposable Windows Chrome preflight to fixed, origin-scoped categories."""
from __future__ import annotations

import json

from .chrome_startup import _ERRORS
from .lab_access import IP, V6, TLS


# These tabs are opened in a new profile only after the real preflight has
# failed. All addresses are local to this lab. None of the pages can count
# toward the named TLS document or its readiness signal.
_CONTROL_ENDPOINTS = {
    "address-https-v4": (IP, True), "address-https-v6": (V6, True),
    "address-http-v4": (IP, False), "address-http-v6": (V6, False),
}
CONTROL_NAMES = tuple(_CONTROL_ENDPOINTS)


def control_urls(lab):
    return [lab.bind(key, host=address, secure=secure)
            for key, (address, secure) in _CONTROL_ENDPOINTS.items()]


_STAGES = {
    "URL_REQUEST_START_JOB": "request",
    "PROXY_RESOLUTION_SERVICE_RESOLVED_PROXY_LIST": "proxyResolved",
    "HOST_RESOLVER_MANAGER_REQUEST": "resolver",
    "HOST_RESOLVER_MANAGER_HOSTS_HIT": "hosts",
    "HOST_RESOLVER_MANAGER_CACHE_HIT": "cache",
    "DNS_TRANSACTION": "dnsQuery",
    "TCP_CONNECT": "tcp",
    "URL_REQUEST_REDIRECTED": "redirect",
    "TCP_CLIENT_SOCKET_POOL_REQUESTED_SOCKET": "pool",
    "TRANSPORT_CONNECT_JOB_CONNECT": "connectJob",
    "HOST_RESOLVER_SERVICE_ENDPOINT_REQUEST": "endpoint",
    "HTTP_STREAM_JOB_CONTROLLER": "stream",
    "HTTP_STREAM_POOL_GROUP_ALIVE": "streamGroup",
    "SOCKET_ALIVE": "socket",
    "TCP_CONNECT_ATTEMPT": "attempt",
    "SSL_CONNECT": "tls",
    "HTTP_TRANSACTION_SEND_REQUEST": "send",
    "HTTP_TRANSACTION_READ_HEADERS": "receive",
}


def _events(data):
    # The reference process is retired even on a failed request. The last
    # event or array may be incomplete. Only decode complete JSON objects.
    decoder = json.JSONDecoder()
    names, offset = decoder.raw_decode(data, data.index("{", data.index('"constants"')))
    types = {code: _STAGES[name] for name, code in names["logEventTypes"].items() if name in _STAGES}
    offset = data.index("[", data.index('"events"', offset)) + 1
    while offset < len(data):
        if data[offset] in " \r\n\t,":
            offset += 1
            continue
        if data[offset] != "{":
            break
        try:
            row, offset = decoder.raw_decode(data, offset)
        except ValueError:
            break
        yield types.get(row.get("type")), row["source"]["id"], row.get("params") or {}


def _summary(data, host):
    rows = list(_events(data))
    names = {host, f"{host}:{TLS}", f"https://{host}:{TLS}"}
    addresses = {f"{IP}:{TLS}": "ipv4", f"[{V6}]:{TLS}": "ipv6"}
    matched = set()
    dependencies = []
    for _, source, info in rows:
        related = info.get("source_dependency")
        if isinstance(related, dict) and type(related.get("id")) is int:
            dependencies.append((source, related["id"]))
        if (info.get("host") in names or info.get("hostname") in names
                or info.get("destination") in names or info.get("group_id") in names
                or str(info.get("url", "")).startswith(f"https://{host}:{TLS}/")
                or info.get("address") in addresses
                or any(item in addresses for item in info.get("address_list", []))):
            matched.add(source)
    for _ in range(6):
        more = {b for a, b in dependencies if a in matched} | {a for a, b in dependencies if b in matched}
        if more <= matched:
            break
        matched.update(more)
    stages, errors, targets = set(), set(), set()
    for stage, source, info in rows:
        if source not in matched:
            continue
        if stage:
            stages.add(stage)
        if stage == "attempt" and "address" in info:
            targets.add(addresses.get(info.get("address"), "other"))
        error = info.get("net_error")
        if type(error) is int and error < 0:
            errors.add(_ERRORS.get(error, "other"))
    return dict(stages=sorted(stages), failures=sorted(errors), attempts=sorted(targets))


def classify(path, host):
    # Never persist raw URLs, cookies, endpoints, process arguments or errors.
    # The enclosing TemporaryDirectory owns the file even if launch fails.
    try:
        with path.open("rb") as stream:
            limit = 8 * 1024 * 1024
            data = stream.read(limit + 1)
            if len(data) > limit:
                return {"status": "oversize"}
        return _summary(data.decode("utf-8", errors="replace"), host)
    except (OSError, AttributeError, KeyError, TypeError, ValueError, RecursionError):
        return {"status": "unavailable"}
    finally:
        path.unlink(missing_ok=True)


def finish_window(process, owner, browser):
    """Ask this one verified Chrome window to flush its network log on exit."""
    import ctypes
    from ctypes import wintypes
    from pathlib import Path
    import subprocess
    import psutil

    if process.poll() is not None:
        return "exited"
    try:
        if process.pid != owner.pid or not owner.is_running() or not Path(owner.exe()).samefile(browser):
            return "unavailable"
        ui = ctypes.WinDLL("user32")
        window_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        ui.EnumWindows.argtypes = [window_proc, wintypes.LPARAM]
        ui.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
        ui.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        ui.IsWindowVisible.argtypes = [wintypes.HWND]
        ui.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]

        def owned(window):
            pid = wintypes.DWORD()
            ui.GetWindowThreadProcessId(window, ctypes.byref(pid))
            if pid.value != owner.pid or not ui.IsWindowVisible(window):
                return False
            name = ctypes.create_unicode_buffer(64)
            return (ui.GetClassNameW(window, name, len(name)) > 0
                    and name.value == "Chrome_WidgetWin_1")

        windows = []

        @window_proc
        def inspect(window, _):
            if owned(window):
                windows.append(window)
            return True

        if not ui.EnumWindows(inspect, 0) or len(windows) != 1:
            return "noSingleWindow"
        if process.poll() is not None or not owned(windows[0]):
            return "changed"
        if not ui.PostMessageW(windows[0], 0x0010, 0, 0):  # WM_CLOSE
            return "unavailable"
        process.wait(timeout=8)
        return "closed"
    except subprocess.TimeoutExpired:
        return "timeout"
    except (OSError, psutil.Error):
        return "unavailable"
