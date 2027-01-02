"""Observe *this* Windows QA app and its WebView2 browser roots across normal close.

Hold read/synchronize handles before asking the UI to close. A vanished WebDriver
window or a released TCP port does not establish that site storage was flushed.
This module never terminates a process, reads cookies or opens a process token.
"""
from __future__ import annotations

import ctypes
from ctypes import wintypes
from pathlib import PureWindowsPath
import time

from native_application_shutdown import ApplicationShutdownTimeout
from native_windows_integrity import process_table, select_driver_processes
from native_windows_logged_adapter import registered_image, verified_parent
from native_windows_webview import capture_hosted


class Process:
    def __init__(self, pid, role):
        self.pid, self.role = pid, role
        self.api = ctypes.WinDLL("kernel32", use_last_error=True)
        h, d, b = wintypes.HANDLE, wintypes.DWORD, wintypes.BOOL
        ft, ptr = wintypes.FILETIME, ctypes.POINTER
        for name, args, result in (
            ("OpenProcess", [d, b, d], h),
            ("GetProcessTimes", [h, *([ptr(ft)] * 4)], b),
            ("QueryFullProcessImageNameW", [h, d, wintypes.LPWSTR, ptr(d)], b),
            ("WaitForSingleObject", [h, d], d),
            ("GetExitCodeProcess", [h, ptr(d)], b),
            ("CloseHandle", [h], b),
        ):
            fn = getattr(self.api, name)
            fn.argtypes, fn.restype = args, result
        self.handle = self.api.OpenProcess(0x00100000 | 0x1000, False, pid)
        if not self.handle:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            times = [ft() for _ in range(4)]
            if not self.api.GetProcessTimes(self.handle, *(ctypes.byref(x) for x in times)):
                raise ctypes.WinError(ctypes.get_last_error())
            self.created = (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime
            size = d(32768)
            path = ctypes.create_unicode_buffer(size.value)
            if not self.api.QueryFullProcessImageNameW(self.handle, 0, path, ctypes.byref(size)):
                raise ctypes.WinError(ctypes.get_last_error())
            self.image = PureWindowsPath(path.value)
        except BaseException:
            self.close()
            raise

    def exit_code(self, timeout):
        state = self.api.WaitForSingleObject(self.handle, max(0, min(15000, round(timeout * 1000))))
        if state == 258:  # WAIT_TIMEOUT
            return None
        if state != 0:  # WAIT_OBJECT_0
            raise ctypes.WinError(ctypes.get_last_error())
        code = wintypes.DWORD()
        if not self.api.GetExitCodeProcess(self.handle, ctypes.byref(code)):
            raise ctypes.WinError(ctypes.get_last_error())
        return code.value

    def close(self):
        if self.handle:
            self.api.CloseHandle(self.handle)
            self.handle = None


class OwnedShutdown:
    def __init__(self):
        self.held = []
        self.hosted = None

    def close(self):
        for item in self.held:
            item.close()
        self.held.clear()
        if self.hosted is not None:
            self.hosted.adapter.close()
            self.hosted = None

    def wait(self, session, timeout=15, now=time.monotonic):
        start = now()
        for i, item in enumerate(self.held):
            remaining = max(0, timeout - (now() - start))
            if session.deadline is not None:
                remaining = min(remaining, session.deadline.remaining())
            code = item.exit_code(remaining)
            if code is None:
                raise ApplicationShutdownTimeout([
                    {"pid": p.pid, "role": p.role} for p in self.held[i:]
                    if p.exit_code(0) is None
                ] or [{"pid": item.pid, "role": item.role}])
            if code != 0:
                raise RuntimeError(f"Owned Windows {item.role} did not exit normally (code {code})")
        return {
            "transport": "Windows normal process-exit handles",
            "process_ids": [p.pid for p in self.held],
            "application_count": sum(p.role == "application" for p in self.held),
            "browser_root_count": sum(p.role == "WebView2 browser root" for p in self.held),
            "normal_exit": True,
            "duration_sec": now() - start,
        }


def capture(driver, application, *, table=process_table, open_process=Process):
    """Select the exact app and its direct or independently attested hosted WebView2 roots."""
    expected = PureWindowsPath(str(application))
    if not expected.is_absolute() or driver.proc is None or driver.proc.poll() is not None:
        raise RuntimeError("Owned Windows QA driver or application is unavailable")
    rows, root_pid = table(), driver.proc.pid
    # Retain live process objects while establishing ancestry. Parent PIDs alone
    # can be recycled; the launched root is separately held by driver.proc.
    guards = {}
    observed = OwnedShutdown()

    def pin(pid):
        if pid not in guards:
            guards[pid] = open_process(pid, "driver")
        return guards[pid]

    try:
        expected_driver = registered_image(driver)
        if expected_driver is None:
            adapters = dict(select_driver_processes(rows, root_pid, lambda pid: pin(pid).created))
            if root_pid not in adapters:
                raise RuntimeError("Cannot establish the owned Windows native driver tree")
        else:
            # The run's original command wrapper remains intact for diagnostic logs.
            # Its shell is never an eligible parent of a QA app.
            adapters = {verified_parent(driver, rows, pin, expected_driver)}
        for pid, parent, name in rows:
            if parent not in adapters or name.casefold() != expected.name.casefold():
                continue
            item = open_process(pid, "application")
            if item.created >= guards[parent].created and item.image == expected:
                observed.held.append(item)
            else:
                item.close()
        if len(observed.held) != 1:
            raise RuntimeError("Expected one exact QA application below the owned Windows adapter")
        app = observed.held[0]
        direct = False
        for pid, parent, name in rows:
            if parent != app.pid or name.casefold() != "msedgewebview2.exe":
                continue
            direct = True
            item = open_process(pid, "WebView2 browser root")
            if item.created >= app.created and item.image.name.casefold() == "msedgewebview2.exe":
                observed.held.append(item)
            else:
                item.close()
        # Never substitute a different root for a stale or rejected direct
        # child. The hosted path requires the separately verified CI adapter.
        if not direct and expected_driver is not None and getattr(driver, "report_root", None):
            adapter_pid, = adapters
            observed.hosted = capture_hosted(driver.report_root, app, guards[adapter_pid], rows, open_process)
            observed.held.append(observed.hosted.browser)
            guards.pop(adapter_pid)  # keep the adapter handle for both process snapshots
        if len(observed.held) < 2:
            raise RuntimeError("Owned Windows QA application has no attested WebView2 browser root")
        # Reject PID reuse that happened after the snapshot on the driver -> app
        # edge. An exited app in this pre-close call cannot prove ownership.
        chain = list(guards.values()) if expected_driver is not None else [guards[root_pid]]
        if observed.hosted is not None:
            chain.append(observed.hosted.adapter)
        if any(p.exit_code(0) is not None for p in [*observed.held, *chain]):
            raise RuntimeError("Owned Windows process exited before the UI close request")
        return observed
    except BaseException:
        observed.close()
        raise
    finally:
        for handle in guards.values():
            handle.close()
