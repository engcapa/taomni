"""Configure the pinned Chromium network sandbox in a fresh QA profile only."""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from candidate import EXE, require
from package_qa import PROFILE, SLUG, VERSION
from win_process import PTR, api, display_sid, security

userenv = c.WinDLL("userenv", use_last_error=True)
derive = api(userenv, "DeriveAppContainerSidFromAppContainerName", w.LONG, w.LPCWSTR, c.POINTER(PTR))
free_sid = api(security, "FreeSid", PTR, PTR)


def network_sid(exe: Path) -> str:
    # Chromium 158 UtilityAppContainerId uses the UTF-8 program path.
    # GetAppContainerProfileName uses this string as a Windows profile name,
    # independent of the archive and Authenticode signature checks.
    name = "cr.sb.net" + hashlib.sha1(str(exe).encode(), usedforsecurity=False).hexdigest().upper()
    sid = PTR()
    require(derive(name, c.byref(sid)) == 0 and bool(sid.value), "cannot derive network SID")
    try:
        network = display_sid(sid)
        require(re.fullmatch(r"S-1-15-2(?:-\d+){7}", network) is not None, "not a package SID")
        return network
    finally:
        free_sid(sid)


def authorize_runtime(runtime: Path) -> str:
    """Grant RX to the exact container on this instance's signed code only."""
    temp = Path(os.environ["LOCALAPPDATA"]) / "Temp"
    require(runtime.is_dir() and runtime.resolve() == runtime
            and runtime.is_relative_to(temp) and temp.resolve() == temp, "not an isolated QA tree")
    parts = runtime.relative_to(temp).parts
    require(len(parts) == 6 and re.fullmatch(r"TaomniCefQA-[0-9a-f]{32}", parts[0])
            and parts[1:5] == (PROFILE, "plugins", SLUG, "runtime")
            and re.fullmatch(re.escape(VERSION) + r"-[a-f0-9]{16}-[a-f0-9]{16}", parts[-1]),
            "unexpected execution tree")
    sid = network_sid(runtime / EXE)
    # Only the disposable application-code directory gets an inheritable
    # read/execute ACE. No user-data, cache, profile or version ACL is changed.
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    subprocess.run([str(tool), str(runtime), "/grant", f"*{sid}:(OI)(CI)(RX)"],
                   check=True, capture_output=True, timeout=60)
    return sid


def seed_profile(cwd: Path) -> None:
    require(cwd.parent.name == PROFILE and cwd.resolve() == cwd
            and re.fullmatch(r"run-[0-9a-f]{16}", cwd.name), "not a new QA run")
    profile = cwd / "profile"
    profile.mkdir()
    # SystemNetworkContextManager reads this preference before the first
    # network service launch. Never clear a previous failure or edit a user
    # profile. A launch fallback must still fail the live token checks.
    with (profile / "Local State").open("x", encoding="utf-8") as stream:
        json.dump({"net": {"network_service_sandbox": True}}, stream)


def state_after(cwd: Path) -> dict:
    path = cwd / "profile/Local State"
    if not path.is_file() or path.resolve() != path or path.stat().st_size > 4 * 1024**2:
        return {"observed": False}
    try:
        settings = json.loads(path.read_bytes())["net"]
        return {"observed": True, "requested": settings.get("network_service_sandbox") is True,
                "failedLaunchVersion": settings.get("network_service_failed_launch_major_version")}
    except (ValueError, KeyError, TypeError, AttributeError):
        return {"observed": False}
