"""Read X11 window-manager properties and verify the QA keyboard target."""
from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
import re

from .deadline import budget_time as time
from .steps import StepError


Command = Callable[[list[str]], str]
STACK = "_NET_CLIENT_LIST_STACKING"
CLIENTS = "_NET_CLIENT_LIST"
ACTIVE = "_NET_ACTIVE_WINDOW"


def _window_ids(value: str, name: str) -> list[str]:
    match = re.fullmatch(
        re.escape(name) + r"\(WINDOW\): window id #\s*(0x[0-9a-fA-F]{1,8}(?:,\s*0x[0-9a-fA-F]{1,8})*)?",
        value,
    )
    if not match:
        raise StepError(f"native X11: invalid {name} observation")
    if not match[1]:
        return []
    return [f"0x{int(token, 16):x}" for token in match[1].split(",")]


def active_id(command: Command) -> str:
    value = command(["xprop", "-root", ACTIVE])
    if re.fullmatch(ACTIVE + r":\s+not found\.", value):
        return "0x0"
    ids = _window_ids(value, ACTIVE)
    # Xfwm4 can return a zero slot after the active XID on a single-screen display.
    if len(ids) == 2 and ids[1] == "0x0":
        return ids[0]
    if len(ids) != 1:
        raise StepError("native X11: ambiguous active window")
    return ids[0]


def _front_client(command: Command) -> str:
    # Without a stacking order never pick a window by creation order, name or class.
    ids = _window_ids(command(["xprop", "-root", CLIENTS]), CLIENTS)
    active = active_id(command)
    if active == "0x0" or ids.count(active) != 1:
        raise StepError("native X11: no unique managed foreground window")
    return active


def _identity(command: Command, window: str, expected: Path) -> tuple[int, str] | None:
    value = command(["xprop", "-id", window, "WM_CLASS", "_NET_WM_NAME", "_NET_WM_PID"])
    pids = re.findall(r"^_NET_WM_PID\(CARDINAL\) = ([1-9][0-9]{0,9})$", value, re.MULTILINE)
    if len(pids) != 1:
        return None
    try:
        if Path(f"/proc/{pids[0]}/exe").resolve(strict=True) != expected:
            return None
    except (OSError, RuntimeError):
        return None
    return int(pids[0]), value


def _target(command: Command, expected: Path) -> tuple[str, int, str, bool]:
    observation = command(["xprop", "-root", STACK])
    missing = re.fullmatch(STACK + r":\s+not found\.", observation) is not None
    if missing:
        windows = [_front_client(command)]
    else:
        windows = _window_ids(observation, STACK)
    for window in reversed(windows):
        if window == "0x0":
            continue
        try:
            identity = _identity(command, window, expected)
        except StepError:
            continue
        if identity is not None:
            pid, value = identity
            return window, pid, value, missing
    raise StepError(f"native X11: no window belongs to {expected}")


def _keyboard_focus(command: Command, window: str):
    # EWMH activation and X server keyboard focus are separate on LXQt.
    command(["xdotool", "windowfocus", "--sync", window])
    focus = command(["xdotool", "getwindowfocus"])
    try:
        focus_id = int(focus, 16 if focus.startswith("0x") else 10)
    except ValueError as exc:
        raise StepError(f"native X11: invalid keyboard focus {focus!r}") from exc
    if focus_id != int(window, 16):
        raise StepError(f"native X11: keyboard focus is {focus}, expected {window}")


def activate(application: Path, command: Command) -> tuple[str, str]:
    expected = application.resolve()
    window, pid, identity, foreground_only = _target(command, expected)
    if active_id(command) != window:
        if foreground_only:
            raise StepError("native X11: foreground changed before focus")
        command(["wmctrl", "-ia", window])
        deadline = time.time() + 3
        while time.time() < deadline:
            if active_id(command) == window:
                break
            time.sleep(0.1)
        else:
            raise StepError(f"native X11: {window} did not become active")
    _keyboard_focus(command, window)
    if foreground_only:
        if _front_client(command) != window:
            raise StepError("native X11: foreground changed during focus")
        final = _identity(command, window, expected)
        if final is None or final[0] != pid:
            raise StepError("native X11: foreground owner changed during focus")
        identity = final[1]
    return window, identity
