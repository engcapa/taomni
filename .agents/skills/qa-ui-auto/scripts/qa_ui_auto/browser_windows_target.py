"""Read-only Windows anchor geometry and one acknowledged physical input pair.

Only the run-owned fixture exposes these IDs. The provider is never used to invoke
an action. No element names, URLs, text, or provider messages enter the receipt.
"""
from __future__ import annotations

import ctypes as ct
import json
from pathlib import Path
import re
import shutil
import subprocess

from .steps import StepError


class Mouse(ct.Structure):
    _fields_ = [("dx", ct.c_int32), ("dy", ct.c_int32), ("data", ct.c_uint32),
                ("flags", ct.c_uint32), ("time", ct.c_uint32), ("extra", ct.c_size_t)]


class NativeInput(ct.Structure):
    # MOUSEINPUT is the largest member of Win32 INPUT's union on x86 and x64.
    _fields_ = [("kind", ct.c_uint32), ("mouse", Mouse)]


def send_pointer_pair(user, still_owned, receipt):
    """No serial fallback or retry, including when Windows denies injection."""
    def make(flag):
        return NativeInput(0, Mouse(0, 0, 0, flag, 0, 0))
    user.SendInput.argtypes = [ct.c_uint, ct.POINTER(NativeInput), ct.c_int]
    user.SendInput.restype = ct.c_uint
    pair = (NativeInput * 2)(make(0x0002), make(0x0004))
    accepted = user.SendInput(2, pair, ct.sizeof(NativeInput))
    receipt["os_pointer_inputs_accepted"] = accepted
    if accepted == 2:
        return
    # A partial pair cannot pass. Release only the already-inserted press,
    # only over the original owned target; never send another press or click.
    if accepted == 1 and still_owned():
        up = (NativeInput * 1)(make(0x0004))
        receipt["partial_release_accepted"] = user.SendInput(1, up, ct.sizeof(NativeInput)) == 1
    raise StepError("browser_site_click: Windows did not accept the complete original pointer pair")


def _read_anchor(value):
    if not isinstance(value, dict):
        raise StepError("browser_site_click: malformed native anchor observation")
    phase = value.get("state")
    if phase in {"no-provider", "not-exposed"} and set(value) == {"state"}:
        return phase, None  # original authored coordinates remain explicitly unconfirmed by UIA
    if phase != "exact" or set(value) != {"state", "x", "y"}:
        raise StepError("browser_site_click: native anchor is ambiguous, occluded, or not usable")
    dims = [value[k] for k in ("x", "y")]
    if any(type(i) is not int or abs(i) > 100_000 for i in dims):
        raise StepError("browser_site_click: invalid native anchor screen geometry")
    return "exact", tuple(dims)


def observe_fixture_anchor(child, anchor):
    if anchor is None:
        return "not-an-authored-anchor", None
    if type(child) is not int or child <= 0 or not isinstance(anchor, str) or not re.fullmatch(r"671-(?:0[1-9]|1[0-9]|2[0-5])", anchor):
        raise StepError("browser_site_click: invalid controlled child or anchor")
    script = Path(__file__).with_name("browser_windows_anchor.ps1")
    try:
        shell = shutil.which("pwsh.exe") or "powershell.exe"
        result = subprocess.run([shell, "-NoLogo", "-NoProfile", "-NonInteractive", "-File",
                                 str(script), "-ChildHandle", str(child), "-Anchor", anchor],
                                capture_output=True, timeout=6, creationflags=0x08000000)
    except (OSError, subprocess.TimeoutExpired):
        return "no-provider", None
    if result.returncode != 0:
        # A broken observer (including a script parse failure) is not a provider limitation.
        raise StepError("browser_site_click: native accessibility observer failed")
    try:
        data = json.loads(result.stdout.decode("utf-8-sig"))
    except (UnicodeError, ValueError):
        raise StepError("browser_site_click: native anchor observation could not be verified") from None
    return _read_anchor(data)
