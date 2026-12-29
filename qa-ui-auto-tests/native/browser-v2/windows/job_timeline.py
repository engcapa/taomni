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

from probe_modes import INSTALL_WINDOW
from service_labels import DIAGNOSTIC_SERVICES, NETWORK as SERVICE
from candidate import EXE, HOST, require
from sandbox_access import code_access, token_evidence
from startup_access import sample_thread
from network_startup import observe_network_threads
from win_process import (
    HANDLE, INVALID, PTR, Job, api, checked, close, kernel, set_job,
)

create_port = api(kernel, "CreateIoCompletionPort", HANDLE, HANDLE, HANDLE, PTR, w.DWORD)
dequeue = api(kernel, "GetQueuedCompletionStatus", w.BOOL, HANDLE, c.POINTER(w.DWORD),
              c.POINTER(PTR), c.POINTER(PTR), w.DWORD)
in_job = api(kernel, "IsProcessInJob", w.BOOL, HANDLE, HANDLE, c.POINTER(w.BOOL))
query_image = api(kernel, "QueryFullProcessImageNameW", w.BOOL, HANDLE, w.DWORD,
                  w.LPWSTR, c.POINTER(w.DWORD))
NEW, EXIT, ABNORMAL_EXIT = 6, 7, 8
LIMIT = 128
# A Job notification can precede the Chromium broker's initial thread
# token assignment. Deadlines are relative to the first single-thread
# observation. No sample is a prerequisite or substitute for live checks.
FOLLOWUP_MS = (1, 4, 10, 20)
STARTUP_LIMIT_MS = 32
NETWORK_MS = (3, 8, 14, 20, 26, 32, 40, 55, 75, 110, 155)
NETWORK_LIMIT_MS = 200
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
        item["service"] = service if service in DIAGNOSTIC_SERVICES else "unknown"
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


def describe(pid: int, handle: int, runtime: Path, control_image: str | None) -> dict:
    buffer = c.create_unicode_buffer(32768)
    count = w.DWORD(len(buffer))
    checked(query_image(handle, 0, buffer, c.byref(count)))
    path = Path(buffer.value)
    if control_image:
        require(path == runtime / control_image, "unexpected loader control image")
        return {"role": "loader-control"}
    require(path in {runtime / EXE, runtime / HOST}, "unverified image")
    process = psutil.Process(pid)
    args = process.cmdline()
    require(bool(args), "command unavailable")
    # Parent discovery in psutil takes a system snapshot on Windows. A slow
    # snapshot can lose the next child's entire lifetime. The release census
    # checks ancestry independently while all required roles must be alive.
    item = reviewed_switches(args[1:])
    if path == runtime / HOST:
        require(len(args) == 1, "unexpected comparison host arguments")
        item["role"] = "host"
    return item


def failure_roles(job: Job, runtime: Path, pids: list[int]) -> list[dict]:
    """Bounded, best-effort labels from the failed Job, never a release census.

    A child may already be gone while another has only just started. Pin
    each independently and classify before the more expensive environment
    and parent checks. A stale PID must not discard all the other samples.
    """
    result = []
    for pid in pids[:LIMIT]:
        row = {"pid": pid}
        result.append(row)
        try:
            handle = open_member(job, pid)
            try:
                status = process_status(handle)
                if status is None:
                    row.update(describe(pid, handle, runtime, None))
                else:
                    row["exitCode"] = status
            finally:
                close(handle)
        except (OSError, ValueError, psutil.Error) as error:
            row["error"] = error_kind(error)
    return result


class JobTimeline:
    """The reader thread owns all process handles and writes bounded diagnostics."""
    def __init__(self, job: Job, runtime: Path, started: float, record: dict,
                 *, control_image: str | None = None):
        require(control_image in {None, "taomni_loader_control.exe"}, "unexpected control image")
        self.control_image = control_image
        self.observe_install = bool(control_image) or record.get("mode") == INSTALL_WINDOW
        self.network_sid = record.get("expectedNetworkSid")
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
        # The loader can exit before psutil obtains a command line. The
        # pinned Job handle is already sufficient for a direct token query.
        if "tokenMs" not in item:
            try:
                token = token_evidence(handle)
                item.update(token, tokenMs=self.ms())
                if token.get("appContainer") and self.network_sid:
                    item["expectedContainer"] = token.get("containerSid") == self.network_sid
                item.pop("tokenError", None)
            except (OSError, ValueError) as error:
                item["tokenError"] = error_kind(error)
        # Classify a live executable while its command is still available.
        # Access checks use the pinned process handle even on an early exit.
        if process_status(handle) is None:
            try:
                info = describe(pid, handle, self.runtime, self.control_image)
                item.update(info)
                item.pop("sampleError", None)
                item["sampleMs"] = self.ms()
            except (OSError, ValueError, psutil.Error) as error:
                item["sampleError"] = error_kind(error)
        if "primaryRx" not in item and "primaryRxError" not in item:
            try:
                item["primaryRx"] = code_access(handle, self.runtime, bool(self.control_image))
            except (OSError, ValueError) as error:
                item["primaryRxError"] = error_kind(error)
        if process_status(handle) is not None:
            if pid != self.job.pid:
                item.setdefault("startupThread", {"state": "exited", "ms": self.ms()})
            return
        if pid != self.job.pid and "startupThread" not in item:
            # Extra diagnostics follow the mandatory process sample. Never
            # substitute a thread observation for the primary token proof.
            try:
                observation = sample_thread(handle, pid, self.job.handle, self.runtime, bool(self.control_image))
            except (OSError, ValueError, psutil.Error) as error:
                observation = {"state": "unavailable", "error": error_kind(error)}
            item["startupThread"] = {**observation, "ms": self.ms()}
            if self.observe_install and item.get("expectedContainer") is True:
                from loader_install import observes_install_permission
                try:
                    item["installCapability"] = observes_install_permission(handle)
                except (OSError, ValueError) as error:
                    item["installCapabilityError"] = error_kind(error)

    def _follow_startup(self) -> bool:
        """Return whether an early single-thread sample is still outstanding.

        Keep the original evidence. Never block the notification reader to
        wait for a role, resurrect an exited PID or inspect another process.
        A later single live thread need not be the original loader thread.
        """
        if self.control_image:
            return False
        waiting = False
        for pid, (handle, item) in self.pending.items():
            if (pid == self.job.pid or item.get("restricted") is not True
                    or item.get("role") not in {"renderer", "gpu-process", "utility"}):
                continue
            first = item.get("startupThread", {})
            later = item.get("startupFollowup", [])
            last = later[-1] if later else first
            if last.get("state") != "no-thread-token" or len(later) >= len(FOLLOWUP_MS):
                continue
            elapsed = self.ms() - first["ms"]
            if elapsed > STARTUP_LIMIT_MS:
                continue
            if elapsed < FOLLOWUP_MS[len(later)]:
                waiting = True
                continue
            try:
                if process_status(handle) is not None:
                    observation = {"state": "exited"}
                else:
                    observation = sample_thread(handle, pid, self.job.handle, self.runtime, False)
            except (OSError, ValueError, psutil.Error) as error:
                observation = {"state": "unavailable", "error": error_kind(error)}
            item.setdefault("startupFollowup", []).append({**observation, "ms": self.ms()})
            if observation["state"] == "no-thread-token" and len(item["startupFollowup"]) < len(FOLLOWUP_MS):
                waiting = True
        return waiting

    def _follow_network(self) -> bool:
        """Sample only verified network LPACs, without delaying fixture checks."""
        if self.control_image or not self.network_sid:
            return False
        waiting = False
        for pid, (handle, item) in self.pending.items():
            if (pid == self.job.pid or item.get("role") != "utility"
                    or item.get("service") != SERVICE or item.get("sandbox") != "network"
                    or item.get("appContainer") is not True or item.get("expectedContainer") is not True
                    or item.get("containerSid") != self.network_sid
                    or item.get("lpac") is not True or item.get("lpacProbeError")
                    or "sampleError" in item or "tokenError" in item or "exitCode" in item
                    or not 0 <= item.get("integrityRid", -1) <= 4096 or "exitNotice" in item):
                continue
            rows = item.get("networkStartup", [])
            if len(rows) >= len(NETWORK_MS) or (rows and rows[-1]["state"] != "sampled"):
                continue
            if any(row.get("utilityMain") and row.get("childIo") for row in rows):
                continue
            elapsed = self.ms() - item["firstMs"]
            if elapsed > NETWORK_LIMIT_MS:
                continue
            if elapsed < NETWORK_MS[len(rows)]:
                waiting = True
                continue
            try:
                if process_status(handle) is not None:
                    result = {"state": "exited"}
                else:
                    result = observe_network_threads(handle, pid, self.job.handle, self.runtime)
            except (OSError, ValueError) as error:
                result = {"state": "unavailable", "error": error_kind(error)}
            item.setdefault("networkStartup", []).append({**result, "ms": self.ms()})
            waiting |= (result["state"] == "sampled" and len(item["networkStartup"]) < len(NETWORK_MS)
                        and not (result.get("utilityMain") and result.get("childIo")))
        return waiting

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
                waiting = not done and self._follow_startup()
                if not done:
                    waiting |= self._follow_network()
                notice = self._notice(0 if done else 1 if waiting else 8)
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
