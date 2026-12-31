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

from candidate import EXE, QA_IMAGES, VENDOR, require
from package_qa import PROFILE, SLUG, VERSION
from win_process import (HANDLE, PTR, api, checked, close, display_sid, get_info, get_token,
                         kernel, local_free, security)

userenv = c.WinDLL("userenv", use_last_error=True)
derive = api(userenv, "DeriveAppContainerSidFromAppContainerName", w.LONG, w.LPCWSTR, c.POINTER(PTR))
free_sid = api(security, "FreeSid", PTR, PTR)
get_security = api(security, "GetNamedSecurityInfoW", w.DWORD, w.LPCWSTR, w.DWORD, w.DWORD,
                   PTR, PTR, c.POINTER(PTR), PTR, c.POINTER(PTR))
get_ace = api(security, "GetAce", w.BOOL, PTR, w.DWORD, c.POINTER(PTR))
valid_sid = api(security, "IsValidSid", w.BOOL, PTR)
READ_EXECUTE = 0x1200A9  # FILE_GENERIC_READ | FILE_GENERIC_EXECUTE


def current_user_sid() -> str:
    # OWNER RIGHTS may be the only non-system ACE inherited from %TEMP%.
    # Bind loader access directly to this user on the QA code files as well.
    process = api(kernel, "GetCurrentProcess", HANDLE)
    token = HANDLE()
    checked(get_token(process(), 8, c.byref(token)))
    try:
        buf = c.create_string_buffer(1024)
        count = w.DWORD()
        checked(get_info(token, 1, buf, len(buf), c.byref(count)))
        return display_sid(PTR.from_buffer(buf).value)
    finally:
        close(token)


def file_allow_entries(path: Path, sid: str, *, directory=False) -> list[tuple[int, int]]:
    """Return (flags, mask) for every ordinary allow ACE for this SID."""
    require(path.resolve() == path and (path.is_dir() if directory
            else path.is_file() and path.stat().st_nlink == 1),
            "redirected or missing network code")
    acl, descriptor = PTR(), PTR()
    error = get_security(str(path), 1, 4, None, None, c.byref(acl), None, c.byref(descriptor))
    if error:
        raise c.WinError(error)
    try:
        require(acl.value, "missing network service DACL")
        # The Windows ACL header contains AceCount at offset 4. GetAce
        # bounds-checks each entry in this system-allocated descriptor.
        count = w.WORD.from_address(acl.value + 4).value
        entries = []
        for index in range(count):
            ace = PTR()
            checked(get_ace(acl, index, c.byref(ace)))
            offset = ace.value
            if c.c_ubyte.from_address(offset).value != 0:  # ACCESS_ALLOWED_ACE_TYPE
                continue
            flags = c.c_ubyte.from_address(offset + 1).value
            require(w.WORD.from_address(offset + 2).value >= 16 and valid_sid(offset + 8),
                    "malformed network file ACE")
            if display_sid(offset + 8) == sid:
                entries.append((flags, w.DWORD.from_address(offset + 4).value))
        return entries
    finally:
        local_free(descriptor)


def inherited_rx(path: Path, sid: str, *, exact=True) -> bool:
    """Check that the inspected allowance was inherited and applies here."""
    entries = file_allow_entries(path, sid)
    if any(not flags & 0x10 or flags & 0x08 for flags, _ in entries):
        return False  # INHERITED_ACE, INHERIT_ONLY_ACE
    masks = [mask for _, mask in entries]
    if exact:
        return masks == [READ_EXECUTE]
    return any(mask & READ_EXECUTE == READ_EXECUTE for mask in masks)


def observed_access(runtime: Path, sid: str) -> dict:
    files = sorted(QA_IMAGES | {VENDOR, "icudtl.dat", "resources.pak", "v8_context_snapshot.bin"})
    user = current_user_sid()
    return {name: {"networkRxOnly": inherited_rx(runtime / name, sid),
                   "userReadable": inherited_rx(runtime / name, user, exact=False)} for name in files}


def network_name(exe: Path) -> str:
    # Chromium 158 UtilityAppContainerId uses the UTF-8 program path.
    # GetAppContainerProfileName uses this string as a Windows profile name,
    # independent of the archive and Authenticode signature checks.
    return "cr.sb.net" + hashlib.sha1(str(exe).encode(), usedforsecurity=False).hexdigest().upper()


def network_sid(exe: Path) -> str:
    name = network_name(exe)
    sid = PTR()
    require(derive(name, c.byref(sid)) == 0 and bool(sid.value), "cannot derive network SID")
    try:
        network = display_sid(sid)
        require(re.fullmatch(r"S-1-15-2(?:-\d+){7}", network) is not None, "not a package SID")
        return network
    finally:
        free_sid(sid)


def validate_runtime(runtime: Path) -> None:
    temp = Path(os.environ["LOCALAPPDATA"]) / "Temp"
    require(runtime.is_dir() and runtime.resolve() == runtime
            and runtime.is_relative_to(temp) and temp.resolve() == temp, "not an isolated QA tree")
    parts = runtime.relative_to(temp).parts
    require(parts and re.fullmatch(r"TaomniCefQA-[0-9a-f]{32}", parts[0]), "unexpected execution owner")
    if len(parts) == 2 and re.fullmatch(r"g-[0-9a-f]{12}", parts[1]):
        require(len(str(runtime).encode("utf-16-le")) <= 192, "oversized compact execution tree")
        return
    require(len(parts) == 6 and parts[1:5] == (PROFILE, "plugins", SLUG, "runtime")
            and re.fullmatch(re.escape(VERSION) + r"-[a-f0-9]{16}-[a-f0-9]{16}", parts[-1]),
            "unexpected execution tree")


def authorize_runtime(runtime: Path) -> str:
    """Grant RX to the exact container on this instance's signed code only."""
    validate_runtime(runtime)
    sid = network_sid(runtime / EXE)
    # Inherit read/execute on the disposable application code only. Keep
    # the network SID separate from the launching user. No user-data,
    # cache, profile or installed version ACL is changed.
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    subprocess.run([str(tool), str(runtime), "/grant", f"*{sid}:(OI)(CI)(RX)",
                    f"*{current_user_sid()}:(OI)(CI)(RX)"],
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


def profile_observation(cwd: Path, runtime: Path) -> dict:
    """Distinguish an untouched seed from the profile actually used by CEF."""
    default = cwd / "profile/Default"
    return {
        **state_after(cwd),
        "defaultCreated": default.is_dir() and default.resolve() == default,
        "stateBesideExecutable": any(os.path.lexists(runtime / name) for name in
                                     ("profile", "Local State", "Default", "cef.log")),
    }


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
