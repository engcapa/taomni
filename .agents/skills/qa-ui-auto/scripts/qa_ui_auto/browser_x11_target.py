"""Check a controlled fixture anchor, without inspecting or operating other windows."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess

from .steps import StepError


def lookup(pid, title, geometry, anchor):
    if anchor is None:
        return "not-applicable", None
    data = {"pid": pid, "title": title, "anchor": anchor,
            "bounds": [geometry[k] for k in ("x", "y", "width", "height")]}
    try:
        out = subprocess.run(["/usr/bin/python3", "-I", str(Path(__file__).with_name("browser_x11_atspi.py"))],
                             input=json.dumps(data), capture_output=True, text=True, timeout=7, check=False)
        if out.returncode:
            raise ValueError()
        reply = json.loads(out.stdout)
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        raise StepError("browser_site_click: owned X11 link observer unavailable") from error
    if not isinstance(reply, dict):
        raise StepError("browser_site_click: invalid original X11 observation")
    state = reply.get("state")
    if state in {"not-exposed", "no-provider"} and set(reply) == {"state"}:
        return state, None
    if state != "exact" or set(reply) != {"state", "x", "y"} or any(type(reply[k]) is not int for k in ("x", "y")):
        raise StepError("browser_site_click: original X11 link ambiguous, obscured or unverified")
    x, y = reply["x"], reply["y"]
    left, top, width, height = data["bounds"]
    if not (left <= x < left+width and top <= y < top+height):
        raise StepError("browser_site_click: observed X11 anchor escaped its window")
    return state, (x, y)


def confirm(first, current):
    if first[0] == "exact" and current != first:
        raise StepError("browser_site_click: original X11 link changed before input")
