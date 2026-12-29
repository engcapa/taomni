"""Bind an offline-report exit to main even when the author owns another X11 window."""
from __future__ import annotations

from pathlib import Path
import subprocess

from native_window_close_x11 import managed_windows, owned_application_pid
from .browser_x11_client_geometry import read
from .steps import StepError


# Use immutable desktop labels and physical client bounds. Do not identify or
# close a window by its title, stacking order, focus or a testcase-supplied ID.
_MAIN = """
const done = arguments[arguments.length - 1];
const api = window.__TAURI_INTERNALS__;
if (window !== window.top || api?.metadata?.currentWindow?.label !== "main") {
  done(null);
} else {
  const get = action => api.invoke("plugin:window|" + action, {label: "main"});
  Promise.all([get("inner_position"), get("inner_size"), get("is_visible")])
    .then(([{x,y}, {width,height}, visible]) => {
      done(visible === true && api.metadata.currentWindow.label === "main"
        ? {x,y,width,height} : null);
    }, () => done(null));
}
"""


def _bounds(session) -> dict:
    actual = session.request("POST", session.endpoint("/execute/async"), {"script": _MAIN, "args": []})
    if (not isinstance(actual, dict) or set(actual) != {"x", "y", "width", "height"}
            or any(type(value) is not int for value in actual.values())
            or min(actual["width"], actual["height"]) < 1):
        raise StepError("offline report restart: missing main client bounds")
    return actual


def _roles(processes: dict[int, str], proc: Path = Path("/proc")) -> set[str]:
    # Inspect only the storage processes from the same launcher group. The
    # caller waits for these exact kernel identities before releasing the driver.
    found = set()
    for pid, started in processes.items():
        entry = proc / str(pid)
        image = (entry / "exe").resolve(strict=True).name
        fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
        if fields[0] == "Z" or fields[19] != started:
            raise StepError("offline report restart: stale storage process")
        found.add(image)
    if not {"WebKitNetworkProcess", "WebKitWebProcess"} <= found:
        raise StepError("offline report restart: missing WebKit storage process")
    return found


def _owned_bounds(pid: int, count: int) -> dict:
    owned = [xid for xid, owner in managed_windows() if owner == pid]
    if len(owned) != count or len(set(owned)) != count:
        raise StepError("offline report restart: unexpected managed windows")
    return {xid: read(xid) for xid in owned}


def close_main(session, processes: dict[int, str], report) -> dict:
    application = session.application
    pid = owned_application_pid(application, processes)
    count = 2 if report.location == "detached" else 1
    roles = _roles(processes)
    main = _bounds(session)
    windows = _owned_bounds(pid, count)
    matches = [xid for xid, bounds in windows.items() if bounds == main]
    if len(matches) != 1:
        raise StepError("offline report restart: no unique owned main X11 client")
    if (session.request("GET", session.endpoint("/window")) != report.main
            or _bounds(session) != main or _owned_bounds(pid, count) != windows
            or roles != _roles(processes) or owned_application_pid(application, processes) != pid):
        raise StepError("offline report restart: main owner changed before close")
    xid = matches[0]
    subprocess.run(["wmctrl", "-ic", xid], capture_output=True, text=True, timeout=5, check=True)
    return {"transport": "X11 window-manager close", "application": str(application.resolve()),
            "pid": pid, "window_id": xid, "window_closed": False, "matchedMain": True,
            "ownedWindows": count, "webKitStorageObserved": True}
