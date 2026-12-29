"""Observe two Chromium startup markers only inside an owned network child.

Thread names are optional diagnostics. They do not establish sandbox state
or a crash site. Never attach a debugger or read a remote memory region,
stack, register, environment or handle table to obtain these markers.
"""
from __future__ import annotations

import _winapi
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path

from candidate import require
from startup_access import (
    QUERY_PROCESS, QUERY_THREAD, check_member, open_thread, thread_ids, thread_owner,
)
from win_process import HANDLE, PTR, api, checked, close, kernel, local_free

MAX_THREADS = 32
NAMES = {"network.CrUtilityMain": "utilityMain", "Chrome_ChildIOThread": "childIo"}
description = (api(kernel, "GetThreadDescription", c.c_long, HANDLE, c.POINTER(PTR))
               if hasattr(kernel, "GetThreadDescription") else None)


def named_marker(pid: int, tid: int) -> str | None:
    """Return only a closed category. Unrelated names never enter the receipt."""
    require(description is not None, "thread descriptions unavailable")
    thread = checked(open_thread(QUERY_THREAD, False, tid))
    text = PTR()
    try:
        require(thread_owner(thread) == pid, "changed thread owner")
        result = description(thread, c.byref(text))
        if result < 0:
            raise OSError("thread name unavailable")
        return NAMES.get(c.wstring_at(text)) if text.value else None
    finally:
        if text.value:
            local_free(text)
        close(thread)


def observe_network_threads(process: int, pid: int, job: int, runtime: Path) -> dict:
    check_member(process, pid, job, runtime, False)
    if description is None:
        return {"state": "unsupported"}
    # Use the same query rights as the startup token observer. Both handles
    # must describe this Job's verified executable, even during fast restarts.
    query = _winapi.OpenProcess(QUERY_PROCESS, False, pid)
    try:
        check_member(query, pid, job, runtime, False)
        threads = thread_ids(query, pid, MAX_THREADS + 1)
    finally:
        close(query)
    hits = set()
    unavailable = 0
    for tid in threads[:MAX_THREADS]:
        try:
            marker = named_marker(pid, tid)
        except (OSError, ValueError):
            unavailable += 1
            continue
        if marker:
            hits.add(marker)
    return {
        "state": "sampled", "threads": min(len(threads), MAX_THREADS),
        "truncated": len(threads) > MAX_THREADS, "unavailable": unavailable,
        "utilityMain": "utilityMain" in hits, "childIo": "childIo" in hits,
    }
