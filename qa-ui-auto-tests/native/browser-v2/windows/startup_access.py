"""Read-only startup observations for a verified child of the private QA Job.

Chromium can supply the initial thread with a different token. Only sample
a token on an unambiguous single-thread child. The separate network startup
observer reads fixed name markers without accessing any thread tokens.
Neither observation can authorize load.
"""
from __future__ import annotations

import ctypes as c
import _winapi
from ctypes import wintypes as w
from pathlib import Path

from candidate import EXE, require
from network_sandbox import validate_runtime
from sandbox_access import CONTROL_FILES, check_code_descriptors
from win_process import HANDLE, api, checked, close, kernel, security

open_thread = api(kernel, "OpenThread", HANDLE, w.DWORD, w.BOOL, w.DWORD)
thread_owner = api(kernel, "GetProcessIdOfThread", w.DWORD, HANDLE)
process_id = api(kernel, "GetProcessId", w.DWORD, HANDLE)
job_member = api(kernel, "IsProcessInJob", w.BOOL, HANDLE, HANDLE, c.POINTER(w.BOOL))
thread_query = api(security, "OpenThreadToken", w.BOOL, HANDLE, w.DWORD, w.BOOL, c.POINTER(HANDLE))
image_name = api(kernel, "QueryFullProcessImageNameW", w.BOOL, HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD))
QUERY_THREAD = 0x0800  # THREAD_QUERY_LIMITED_INFORMATION
TOKEN_QUERY = 0x0008
QUERY_PROCESS = 0x0400  # PROCESS_QUERY_INFORMATION for PSS_CAPTURE_THREADS
NO_TOKEN = 1008
CAPTURE_THREADS = 0x80
WALK_THREADS = 3
NO_MORE_ITEMS = 259
capture = api(kernel, "PssCaptureSnapshot", w.DWORD, HANDLE, w.DWORD, w.DWORD, c.POINTER(HANDLE))
create_marker = api(kernel, "PssWalkMarkerCreate", w.DWORD, c.c_void_p, c.POINTER(HANDLE))
walk = api(kernel, "PssWalkSnapshot", w.DWORD, HANDLE, w.DWORD, HANDLE, c.c_void_p, w.DWORD)
free_marker = api(kernel, "PssWalkMarkerFree", w.DWORD, HANDLE)
free_snapshot = api(kernel, "PssFreeSnapshot", w.DWORD, HANDLE, HANDLE)
current_process = api(kernel, "GetCurrentProcess", HANDLE)


def _ok(status: int) -> None:
    if status:
        raise c.WinError(status)


def thread_ids(process: int, pid: int, limit: int) -> list[int]:
    """Read just the PID and TID from a bounded set of PSS_THREAD_ENTRY records.

    Windows x64 ProcessSnapshot.h places these DWORDs at offsets 16 and 20.
    No contexts, process clone, memory contents or handle table are requested.
    """
    require(c.sizeof(HANDLE) == 8, "x64 Windows thread layout required")
    require(1 <= limit <= 33, "invalid thread sample limit")
    snapshot, marker = HANDLE(), HANDLE()
    _ok(capture(process, CAPTURE_THREADS, 0, c.byref(snapshot)))
    try:
        _ok(create_marker(None, c.byref(marker)))
        try:
            result = []
            for _ in range(limit):
                entry = c.create_string_buffer(120)
                status = walk(snapshot, WALK_THREADS, marker, entry, len(entry))
                if status == NO_MORE_ITEMS:
                    break
                _ok(status)
                require(w.DWORD.from_buffer(entry, 16).value == pid, "unexpected thread owner")
                result.append(w.DWORD.from_buffer(entry, 20).value)
            return result
        finally:
            _ok(free_marker(marker))
    finally:
        _ok(free_snapshot(current_process(), snapshot))


def _threads(process: int, pid: int) -> list[int]:
    return thread_ids(process, pid, 2)


def check_member(process: int, pid: int, job: int, runtime: Path, control: bool) -> None:
    validate_runtime(runtime)
    require(process_id(process) == pid and pid > 0, "changed QA process")
    member = w.BOOL()
    checked(job_member(process, job, c.byref(member)))
    require(member.value, "not an owned QA process")
    path = c.create_unicode_buffer(32768)
    count = w.DWORD(len(path))
    checked(image_name(process, 0, path, c.byref(count)))
    expected = runtime / (CONTROL_FILES[0] if control else EXE)
    require(Path(path.value) == expected, "unexpected QA process image")


def sample_thread(process: int, pid: int, job: int, runtime: Path, control: bool) -> dict:
    check_member(process, pid, job, runtime, control)
    # The pinned Job handle grants limited query only. Windows requires
    # PROCESS_QUERY_INFORMATION for the thread list. Request no VM rights.
    scoped = _winapi.OpenProcess(QUERY_PROCESS, False, pid)
    try:
        check_member(scoped, pid, job, runtime, control)
        threads = _threads(scoped, pid)
    finally:
        close(scoped)
    if len(threads) != 1:
        return {"state": "multiple" if threads else "gone"}
    thread = checked(open_thread(QUERY_THREAD, False, threads[0]))
    query = HANDLE()
    try:
        # The process handle pins the PID. Recheck the thread handle after
        # opening it to exclude an exited or recycled thread from another PID.
        require(thread_owner(thread) == pid, "thread no longer belongs to the QA process")
        if not thread_query(thread, TOKEN_QUERY, True, c.byref(query)):
            error = c.get_last_error()
            if error == NO_TOKEN:
                return {"state": "no-thread-token"}
            raise c.WinError(error)
        return {"state": "sampled", "rx": check_code_descriptors(query, runtime, control)}
    finally:
        if query.value:
            close(query)
        close(thread)
