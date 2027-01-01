"""Read-only Mutter inventory and a single titlebar close for one QA report.

There is no compositor command to close a window. WebDriver clicks the
application control only after both views of the owned main window agree.
"""
from __future__ import annotations

import os
from pathlib import Path
import platform


def require(condition: bool, reason: str):
    if not condition:
        raise ValueError("offline report restart: " + reason)


def supported() -> bool:
    if (platform.system() != "Linux" or os.getenv("XDG_SESSION_TYPE") != "wayland"
            or os.getenv("GDK_BACKEND") != "wayland" or os.getenv("WAYLAND_DISPLAY") != "wayland-qa"
            or any(name in os.environ for name in ("DISPLAY", "XAUTHORITY", "WAYLAND_SOCKET"))):
        return False
    root = Path(os.getenv("XDG_RUNTIME_DIR", ""))
    try:
        if (not root.is_absolute() or root.resolve() != root or root.stat().st_uid != os.getuid()
                or root.stat().st_mode & 0o077 or os.getenv("QA_WAYLAND_INPUT_SOCKET") != str(root / "input.sock")):
            return False
        return all(path.resolve() == path and path.is_socket() and path.stat().st_uid == os.getuid()
                   for path in (root / "wayland-qa", root / "input.sock"))
    except OSError:
        return False


def inventory(state: dict, owner: int) -> list[dict]:
    """Executed only by the private input service after executable and profile matching."""
    require(state["overview"] is False and state["modal_count"] == 0 and state["starting_up"] is False,
            "desktop is not ready")
    result = []
    for row in state["windows"]:
        if row["pid"] != owner:
            continue
        require(all(row[k] is True for k in ("normal", "visible", "wayland"))
                and row["minimized"] is False and type(row["sequence"]) is int and row["sequence"] > 0,
                "unexpected native window")
        result.append({key: row[key] for key in ("pid", "title", "sequence", "frame", "focused")})
    return sorted(result, key=lambda row: row["sequence"])


# Use main's own label and logical client size. Wayland does not expose
# application window positions. Never infer a target from stacking order.
MAIN = """
const done = arguments[arguments.length - 1];
const api = window.__TAURI_INTERNALS__;
const main = () => window === window.top && api?.metadata?.currentWindow?.label === "main";
if (!main()) {
  done(null);
} else {
  api.invoke("plugin:window|title", { label: "main" }).then(title => {
    const buttons = document.querySelectorAll('[data-testid="window-close"]');
    const button = buttons[0];
    const rect = button?.getBoundingClientRect();
    const usable = rect?.width > 0 && rect.height > 0 && !button.disabled
      && button.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
    done(main() && usable ? { title, width: window.innerWidth, height: window.innerHeight,
       buttons: buttons.length, focused: document.hasFocus(), label: "main" } : null);
  }, () => done(null));
}
"""


def snapshot(session, report, pid: int, count: int) -> list[dict]:
    from qa_ui_auto.wayland import command

    require(supported(), "expected the private Mutter input service")
    profile = report.case_dir.resolve().parent / "native-appdata"
    require(profile.is_dir() and profile.resolve() == profile
            and session._window_focus.data_home == str(profile), "not the current profile")
    require(session.request("GET", session.endpoint("/window")) == report.main, "main context changed")
    view = session.request("POST", session.endpoint("/execute/async"), {"script": MAIN, "args": []})
    require(isinstance(view, dict) and view.get("label") == "main" and view.get("focused") is True
            and view.get("buttons") == 1 and view.get("title") == "Taomni",
            "not the focused main document")
    rows = command("report_toplevels", application=str(session.application.resolve()),
                   title=view["title"], data_home=str(profile))
    require(isinstance(rows, list) and len(rows) == count and all(row["pid"] == pid for row in rows)
            and len({row["sequence"] for row in rows}) == count
            and sum(row["focused"] is True for row in rows) == 1, "wrong number or owner of windows")
    main = [row for row in rows if row["title"] == view["title"]]
    require(len(main) == 1 and main[0]["focused"] is True and all(
        type(view[k]) is int and view[k] == main[0]["frame"][k] > 0 for k in ("width", "height")
    ), "wrong main window geometry or focus")
    return rows


def close_main(session, processes, report) -> dict:
    from native_window_close_x11 import owned_application_pid
    from qa_ui_auto.offline_report_linux import _roles

    require(report.location in ("main", "detached") and (report.main != report.target)
            == (report.location == "detached") and supported(), "unexpected report owner or display")
    count = 2 if report.location == "detached" else 1
    pid = owned_application_pid(session.application, processes)
    roles = _roles(processes)
    session.activate_wayland_window()
    first = snapshot(session, report, pid, count)
    require(pid == owned_application_pid(session.application, processes) and roles == _roles(processes),
            "application or WebKit identity changed")
    require(first == snapshot(session, report, pid, count), "main or detached window changed")
    active, = [row for row in first if row["focused"]]
    session.click('[data-testid="window-close"]')
    return {"transport": "Wayland main titlebar close", "application": str(session.application.resolve()),
            "pid": pid, "window_id": active["sequence"], "matchedMain": True,
            "ownedWindows": count, "webKitStorageObserved": True}
