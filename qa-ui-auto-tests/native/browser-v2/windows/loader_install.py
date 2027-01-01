"""Measure installation file access. ACL writes here are limited to inert controls.

The launcher's own identification token and a low-integrity duplicate read
the actual descriptors. Neither is assigned to any process or thread.
"""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
import subprocess

from candidate import EXE, file_digest, require
from network_sandbox import (READ_EXECUTE, current_user_sid, file_allow_entries,
                             inherited_rx, network_sid, validate_runtime)
from sandbox_access import CONTROL_FILES, check_code_descriptors, group_read, identification
from win_process import (HANDLE, PTR, api, checked, close, get_info, get_token, kernel,
                         local_free, security, display_sid)

# DeriveCapabilitySidsFromName("lpacChromeInstallFiles") on Windows. This is
# the capability SID, not the local group SID. The inert child derives it
# independently from the fixed name and the observer checks its access.
INSTALL_SID = ("S-1-15-3-1024-2302894289-466761758-1166120688-1039016420-"
               "2430351297-4240214049-4028510897-3317428798")
get_current = api(kernel, "GetCurrentProcess", HANDLE)
duplicate_query = api(security, "DuplicateTokenEx", w.BOOL, HANDLE, w.DWORD, PTR,
                      w.DWORD, w.DWORD, c.POINTER(HANDLE))
from_sid = api(security, "ConvertStringSidToSidW", w.BOOL, w.LPCWSTR, c.POINTER(PTR))
set_token = api(security, "SetTokenInformation", w.BOOL, HANDLE, w.DWORD, PTR, w.DWORD)
INTEGRITY_CLASS = 25
LOW_SID = "S-1-16-4096"


class Label(c.Structure):
    _fields_ = [("sid", PTR), ("attributes", w.DWORD)]


def integrity_sid(query: HANDLE) -> str:
    buf = c.create_string_buffer(1024)
    count = w.DWORD()
    checked(get_info(query, INTEGRITY_CLASS, buf, len(buf), c.byref(count)))
    return display_sid(PTR.from_buffer(buf).value)


def compare_readers(runtime: Path, *, control: bool = True) -> dict:
    validate_runtime(runtime)
    process = get_current()
    with identification(process) as normal:
        require(integrity_sid(normal) == "S-1-16-8192", "expected an ordinary medium-integrity user")
        regular = check_code_descriptors(normal, runtime, control)
    source, low, sid = HANDLE(), HANDLE(), PTR()
    try:
        checked(get_token(process, 0x0A, c.byref(source)))  # QUERY | DUPLICATE
        # Identification only, QUERY | ADJUST_DEFAULT, no impersonation rights.
        checked(duplicate_query(source, 0x88, None, 1, 2, c.byref(low)))
        checked(from_sid(LOW_SID, c.byref(sid)))
        label = Label(sid, 0x20)  # SE_GROUP_INTEGRITY
        checked(set_token(low, INTEGRITY_CLASS, c.byref(label), c.sizeof(label) + 12))
        require(integrity_sid(low) == LOW_SID and integrity_sid(source) == "S-1-16-8192",
                "integrity control failed")
        return {"normal": regular, "low": check_code_descriptors(low, runtime, control)}
    finally:
        if sid.value:
            local_free(sid)
        if low.value:
            close(low)
        if source.value:
            close(source)


def observes_install_permission(process: int) -> bool:
    with identification(process) as token:
        require(not group_read(token, None), "expected an isolated child")
        return group_read(token, INSTALL_SID)


def grant_control_files(runtime: Path, hashes: dict[str, str]) -> None:
    """The only permitted target is the fresh two-file inert comparison."""
    validate_runtime(runtime)
    require(set(hashes) == set(CONTROL_FILES)
            and set(runtime.iterdir()) == {runtime / name for name in CONTROL_FILES},
            "expected exactly the loader controls")
    package_sid = network_sid(runtime / EXE)
    user = current_user_sid()

    def readback(applied: bool) -> None:
        for name in (".", *CONTROL_FILES):
            path = runtime / name
            directory = name == "."
            require(not file_allow_entries(path, package_sid, directory=directory),
                    "unexpected package access in installation control")
            grants = file_allow_entries(path, INSTALL_SID, directory=directory)
            expected = [(3 if directory else 0x10, READ_EXECUTE)] if applied else []
            require(grants == expected, "unexpected installation capability access")
            if not directory:
                require(file_digest(path) == hashes[name], "loader bytes changed")
                if applied:
                    require(inherited_rx(path, user, exact=False), "missing user RX")

    readback(False)
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    subprocess.run([str(tool), str(runtime), "/grant", f"*{INSTALL_SID}:(OI)(CI)(RX)",
                    f"*{user}:(OI)(CI)(RX)"], check=True, capture_output=True, timeout=30)
    readback(True)
