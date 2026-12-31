"""Read-only access observations for a pinned process in the disposable QA Job.

An identification-level token is valid for AccessCheck, never for acting as
the child. No descriptors are applied to any object. Keep the probes bounded
to known code names and memory-only Windows package groups.
"""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import re
import stat

from candidate import CLIENT, EXE, require
from network_sandbox import READ_EXECUTE, get_security
from win_process import (HANDLE, PTR, api, checked, close, get_token, inspect_process_token,
                         local_free, security)

duplicate = api(security, "DuplicateToken", w.BOOL, HANDLE, c.c_int, c.POINTER(HANDLE))
from_sddl = api(security, "ConvertStringSecurityDescriptorToSecurityDescriptorW", w.BOOL,
                w.LPCWSTR, w.DWORD, c.POINTER(PTR), PTR)
access_check = api(security, "AccessCheck", w.BOOL, PTR, HANDLE, w.DWORD, PTR, PTR,
                   c.POINTER(w.DWORD), c.POINTER(w.DWORD), c.POINTER(w.BOOL))
MAPPING = (w.DWORD * 4)(0x120089, 0x120116, 0x1200A0, 0x1F01FF)
CONTROL_FILES = ("taomni_loader_control.exe", "taomni_loader_marker.dll")
ENGINE_FILES = (EXE, "chrome_elf.dll", CLIENT, "libcef.dll")


@contextmanager
def identification(process: int):
    primary, query = HANDLE(), HANDLE()
    try:
        checked(get_token(process, 0x000A, c.byref(primary)))  # TOKEN_QUERY | TOKEN_DUPLICATE
        checked(duplicate(primary, 1, c.byref(query)))  # SecurityIdentification
        yield query
    finally:
        if query.value:
            close(query)
        if primary.value:
            close(primary)


def permits(query: HANDLE, descriptor: PTR, wanted: int) -> bool:
    privileges = c.create_string_buffer(256)
    length = w.DWORD(len(privileges))
    granted, allowed = w.DWORD(), w.BOOL()
    checked(access_check(descriptor, query, wanted, MAPPING, privileges, c.byref(length),
                         c.byref(granted), c.byref(allowed)))
    require(granted.value == (wanted if allowed.value else 0), "ambiguous access result")
    return bool(allowed.value)


def group_read(query: HANDLE, group: str | None) -> bool:
    acl = "O:SYG:SYD:(A;;0x1;;;WD)"
    if group:
        acl += f"(A;;0x1;;;{group})"
    descriptor = PTR()
    checked(from_sddl(acl, 1, c.byref(descriptor), None))
    try:
        return permits(query, descriptor, 1)
    finally:
        local_free(descriptor)


def package_access(process: int, sid: str) -> dict:
    """Cross-check the package SID before interpreting ALL APPLICATION PACKAGES."""
    require(re.fullmatch(r"S-1-15-2(?:-\d+){7}", sid), "unexpected package SID")
    with identification(process) as query:
        require(not group_read(query, None) and group_read(query, sid), "package controls failed")
        all_apps = group_read(query, "S-1-15-2-1")
        restricted_apps = group_read(query, "S-1-15-2-2")
        require(all_apps or restricted_apps, "indeterminate package group access")
        return {"allApplications": all_apps, "restrictedApplications": restricted_apps,
                "lpac": not all_apps and restricted_apps}


def token_evidence(process: int) -> dict:
    result = inspect_process_token(process)
    if result["appContainer"]:
        try:
            probe = package_access(process, result["containerSid"])
            result["packageAccess"] = probe
            if "lpac" in result:
                require(result["lpac"] == probe["lpac"], "conflicting LPAC observations")
            result["lpac"] = probe["lpac"]
        except (OSError, ValueError) as error:
            # Do not erase the actual token or infer isolation when a child
            # disappears, access is declined or the two probes disagree.
            result.pop("lpac", None)
            result["lpacProbeError"] = getattr(error, "winerror", None) or type(error).__name__
    return result


def code_access(process: int, runtime: Path, control: bool) -> dict:
    """Sample the initial *primary* token, not a loader thread's effective token."""
    with identification(process) as query:
        return check_code_descriptors(query, runtime, control)


def check_code_descriptors(query: HANDLE, runtime: Path, control: bool) -> dict:
    results = {}
    for name in (".", *(CONTROL_FILES if control else ENGINE_FILES)):
        descriptor = PTR()
        # Owner, primary group and DACL only. No SACL or privilege change.
        error = get_security(str(runtime / name), 1, 7, None, None, None, None, c.byref(descriptor))
        if error:
            raise c.WinError(error)
        try:
            results[name] = permits(query, descriptor, READ_EXECUTE)
        finally:
            local_free(descriptor)
    return results


# Distinguish reading/listing data from modifying any one attribute or ACL.
# A combined request for GENERIC_WRITE could miss individual granted rights.
WRITE_BITS = (0x2, 0x4, 0x10, 0x40, 0x100, 0x10000, 0x40000, 0x80000)


def directory_access(process: int, runtime: Path, cwd: Path) -> dict:
    """Use only the pinned network process and its own disposable directories."""
    from network_directory import directory

    startup = directory(cwd, runtime)
    paths = {
        "installation": runtime,
        **{name: runtime / name for name in ENGINE_FILES},
        "startup": startup, "dictionaries": startup / "Dictionaries",
        "owner": cwd, "profile": cwd / "profile", "localState": cwd / "profile/Local State",
    }
    result = {}
    with identification(process) as query:
        for key, path in paths.items():
            require(path.resolve(strict=True) == path and not path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT,
                    "redirected network access target")
            descriptor = PTR()
            error = get_security(str(path), 1, 7, None, None, None, None, c.byref(descriptor))
            if error:
                raise c.WinError(error)
            try:
                result[key] = {
                    "read": permits(query, descriptor, 1),
                    "rx": permits(query, descriptor, READ_EXECUTE),
                    "modify": any(permits(query, descriptor, bit) for bit in WRITE_BITS),
                }
            finally:
                local_free(descriptor)
    return result
