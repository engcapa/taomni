"""Check a controlled fixture anchor, without inspecting or operating other windows."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess

from .steps import StepError


def _unique_fields(pairs):
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate observer field")
    return value


def lookup(pid, title, geometry, anchor):
    if anchor is None:
        return "not-applicable", None
    data = {"pid": pid, "title": title, "anchor": anchor,
            "bounds": [geometry[k] for k in ("x", "y", "width", "height")]}
    try:
        out = subprocess.run(["/usr/bin/python3", "-I", str(Path(__file__).with_name("browser_x11_atspi.py"))],
                             input=json.dumps(data).encode("ascii"), stdout=subprocess.PIPE,
                             stderr=subprocess.DEVNULL, timeout=7, check=False)
    except subprocess.TimeoutExpired:
        raise StepError("browser_site_click: owned X11 link observer unavailable (timeout)") from None
    except OSError:
        raise StepError("browser_site_click: owned X11 link observer unavailable (launch)") from None
    if out.returncode:
        category = "signal" if out.returncode < 0 else "exit"
        raise StepError(f"browser_site_click: owned X11 link observer unavailable ({category}:{abs(out.returncode)})")
    # The owned helper emits one short ASCII object. Never recover by selecting a
    # plausible-looking line out of chatter or use a diagnostic as a coordinate.
    if not isinstance(out.stdout, bytes) or not 1 <= len(out.stdout) <= 192:
        raise StepError("browser_site_click: owned X11 link observer unavailable (reply-size)")
    try:
        reply = json.loads(out.stdout.decode("ascii"), object_pairs_hook=_unique_fields)
    except (UnicodeError, ValueError):
        raise StepError("browser_site_click: owned X11 link observer unavailable (reply-format)") from None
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
