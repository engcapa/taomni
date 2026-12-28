"""Observe a single Windows QA Job from before assignment until final cleanup.

Job notifications help distinguish short-lived children and network service
restarts. They are best effort on Windows. Never use them in place of the
live process, token, HWND and DLL checks immediately before fixture release.
"""
from __future__ import annotations

import _winapi
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import threading
import time

import psutil

from candidate import EXE, HOST, require
from win_process import (
    HANDLE, INVALID, PTR, Job, api, checked, close, inspect_process_token, kernel, set_job,
)

create_port = api(kernel, "CreateIoCompletionPort", HANDLE, HANDLE, HANDLE, PTR, w.DWORD)
dequeue = api(kernel, "GetQueuedCompletionStatus", w.BOOL, HANDLE, c.POINTER(w.DWORD),
              c.POINTER(PTR), c.POINTER(PTR), w.DWORD)
in_job = api(kernel, "IsProcessInJob", w.BOOL, HANDLE, HANDLE, c.POINTER(w.BOOL))
NEW, EXIT, ABNORMAL_EXIT = 6, 7, 8
LIMIT = 128
SERVICE = "network.mojom.NetworkService"
FORBIDDEN = frozenset({
    "--no-sandbox", "--disable-gpu-sandbox", "--single-process",
    "--remote-debugging-port", "--remote-debugging-pipe",
    "--disable-web-security", "--in-process-gpu",
})


class Association(c.Structure):
    _fields_ = [("key", PTR), ("port", HANDLE)]


def reviewed_switches(args: list[str]) -> dict:
    """Retain only reviewed process classifications, never the command line."""
    switches = {}
    for arg in args:
        if not arg.startswith("--"):
            continue
        key, _, value = arg.partition("=")
        if key in FORBIDDEN:
            raise ValueError("forbidden switch in observed command")
        if key in {"--type", "--service-sandbox-type", "--utility-sub-type"}:
            require(key not in switches, "duplicate process classification")
            switches[key] = value
    role = switches.get("--type", "browser")
    item = {"role": role if role in {"browser", "renderer", "gpu-process", "utility"} else "unknown"}
    if "--type" in switches and role == "browser":
        item["role"] = "unknown"
    if role == "utility":
        service = switches.get("--utility-sub-type")
        sandbox = switches.get("--service-sandbox-type", "default")
        item["service"] = service if service in {SERVICE, "storage.mojom.StorageService"} else "unknown"
        item["sandbox"] = sandbox if sandbox in {"default", "service", "network", "none"} else "unknown"
    return item


def error_kind(error: Exception) -> str:
    return type(error).__name__ + (f":{error.winerror}" if getattr(error, "winerror", None) else "")


def open_member(job: Job, pid: int) -> int:
    """Pin the process object, then check membership before inspecting anything."""
    handle = _winapi.OpenProcess(0x101000, False, pid)  # SYNCHRONIZE | QUERY_LIMITED_INFORMATION
    try:
        member = w.BOOL()
        checked(in_job(handle, job.handle, c.byref(member)))
        require(member.value, "no longer a member of the observed job")
        return handle
    except BaseException:
        close(handle)
        raise


def process_status(handle: int) -> int | None:
    if _winapi.WaitForSingleObject(handle, 0) == _winapi.WAIT_TIMEOUT:
        return None
    return _winapi.GetExitCodeProcess(handle)


def describe(pid: int, handle: int, runtime: Path) -> dict:
    process = psutil.Process(pid)
    path = Path(process.exe()).resolve()
    require(path in {runtime / EXE, runtime / HOST}, "unverified image")
    args = process.cmdline()
    require(bool(args), "command unavailable")
    item = {"parentPid": process.ppid(), **reviewed_switches(args[1:])}
    if path == runtime / HOST:
        require(len(args) == 1, "unexpected comparison host arguments")
        item["role"] = "host"
    try:
        item.update(inspect_process_token(handle))
    except OSError as error:
        item["tokenError"] = error_kind(error)
    return item


class JobTimeline:
    """The reader thread owns all process handles and writes bounded diagnostics."""
    def __init__(self, job: Job, runtime: Path, started: float, record: dict):
        self.job, self.runtime, self.started = job, runtime, started
        self.pending = {}
        self.entries = []
        self.trace = record["jobTimeline"] = {"processes": self.entries}
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self._read, name="cef-job-observer")
        self.port = None

    def ms(self):
        return round((time.monotonic() - self.started) * 1000, 2)

    def __enter__(self):
        require(self.job.pid is None, "observation must precede launch")
        self.port = checked(create_port(INVALID, None, None, 1))
        try:
            association = Association(1, self.port)
            # JobObjectAssociateCompletionPortInformation
            checked(set_job(self.job.handle, 7, c.byref(association), c.sizeof(association)))
            self.thread.start()
        except BaseException:
            close(self.port)
            raise
        return self

    def _notice(self, timeout):
        code, key, pid = w.DWORD(), PTR(), PTR()
        if not dequeue(self.port, c.byref(code), c.byref(key), c.byref(pid), timeout):
            error = c.get_last_error()
            if error == _winapi.WAIT_TIMEOUT:
                return None
            raise c.WinError(error)
        require(key.value == 1, "unexpected job notification")
        return code.value, pid.value

    def _new(self, pid, source):
        if pid in self.pending:
            return
        if len(self.entries) >= LIMIT:
            self.trace["truncated"] = True
            return
        item = {"pid": pid, "firstMs": self.ms(), "source": source}
        self.entries.append(item)
        try:
            handle = open_member(self.job, pid)
        except (OSError, ValueError) as error:
            item["openError"] = error_kind(error)
            return
        self.pending[pid] = (handle, item)
        self._sample(pid, handle, item)

    def _sample(self, pid, handle, item):
        if process_status(handle) is not None:
            return
        try:
            info = describe(pid, handle, self.runtime)
            item.update(info)
            item.pop("sampleError", None)
            if "integrityRid" in info:
                item.pop("tokenError", None)
            item["sampleMs"] = self.ms()
        except (OSError, ValueError, psutil.Error) as error:
            item["sampleError"] = error_kind(error)

    def _scan(self, final=False):
        if not final:
            for pid in self.job.members() - self.pending.keys():
                self._new(pid, "census")
        for pid, (handle, item) in list(self.pending.items()):
            status = process_status(handle)
            if status is not None:
                item.update(exitCode=status, exitMs=self.ms())
            elif not final:
                # A NEW_PROCESS notification can arrive before a suspended
                # utility's loader and primary token have settled.
                if "sampleMs" not in item or "tokenError" in item or item.get("role") == "unknown":
                    self._sample(pid, handle, item)
                continue
            else:
                item["liveAtStop"] = True
            close(handle)
            del self.pending[pid]

    def _read(self):
        try:
            while True:
                done = self.stop.is_set()
                notice = self._notice(0 if done else 8)
                if notice:
                    code, pid = notice
                    if code == NEW:
                        self._new(pid, "job")
                    elif code in (EXIT, ABNORMAL_EXIT):
                        if pid in self.pending:
                            self.pending[pid][1]["exitNotice"] = "abnormal" if code == ABNORMAL_EXIT else "exit"
                        else:
                            self.trace["unmatchedExits"] = self.trace.get("unmatchedExits", 0) + 1
                else:
                    self._scan(final=done)
                    if done:
                        break
        except Exception as error:
            self.trace["readerError"] = error_kind(error)
        finally:
            for handle, _ in self.pending.values():
                close(handle)
            self.pending.clear()

    def __exit__(self, *_):
        self.stop.set()
        self.thread.join()
        close(self.port)
