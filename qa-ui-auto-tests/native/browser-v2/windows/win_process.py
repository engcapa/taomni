"""Restricted Windows QA supervisor. Every handle belongs to the current run."""
from __future__ import annotations

import _winapi
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import secrets
import subprocess
import time

from candidate import require

kernel = c.WinDLL("kernel32", use_last_error=True)
security = c.WinDLL("advapi32", use_last_error=True)
DWORD = w.DWORD
PTR = c.c_void_p
HANDLE = w.HANDLE
BOOL = w.BOOL
PDWORD = c.POINTER(DWORD)
INVALID = PTR(-1).value
CREATE_SUSPENDED = 0x00000004
CREATE_NO_WINDOW = 0x08000000
KILL_ON_JOB_CLOSE = 0x2000


def api(lib, name, result, *args):
    fn = getattr(lib, name)
    fn.restype = result
    fn.argtypes = list(args)
    return fn


def checked(value):
    if not value or value == INVALID:
        raise c.WinError(c.get_last_error())
    return value


create_job = api(kernel, "CreateJobObjectW", HANDLE, PTR, w.LPCWSTR)
set_job = api(kernel, "SetInformationJobObject", BOOL, HANDLE, c.c_int, PTR, DWORD)
query_job = api(kernel, "QueryInformationJobObject", BOOL, HANDLE, c.c_int, PTR, DWORD, PDWORD)
assign = api(kernel, "AssignProcessToJobObject", BOOL, HANDLE, HANDLE)
terminate_job = api(kernel, "TerminateJobObject", BOOL, HANDLE, w.UINT)
resume = api(kernel, "ResumeThread", DWORD, HANDLE)
close = api(kernel, "CloseHandle", BOOL, HANDLE)
create_pipe = api(kernel, "CreateNamedPipeW", HANDLE, w.LPCWSTR, DWORD, DWORD, DWORD,
                  DWORD, DWORD, DWORD, PTR)
connect = api(kernel, "ConnectNamedPipe", BOOL, HANDLE, PTR)
get_peer = api(kernel, "GetNamedPipeClientProcessId", BOOL, HANDLE, PDWORD)
read_pipe = api(kernel, "ReadFile", BOOL, HANDLE, PTR, DWORD, PDWORD, PTR)
write_pipe = api(kernel, "WriteFile", BOOL, HANDLE, PTR, DWORD, PDWORD, PTR)
get_token = api(security, "OpenProcessToken", BOOL, HANDLE, DWORD, c.POINTER(HANDLE))
get_info = api(security, "GetTokenInformation", BOOL, HANDLE, c.c_int, PTR, DWORD, PDWORD)
restricted = api(security, "IsTokenRestricted", BOOL, HANDLE)
sid_count = api(security, "GetSidSubAuthorityCount", c.POINTER(c.c_ubyte), PTR)
sid_rid = api(security, "GetSidSubAuthority", PDWORD, PTR, DWORD)


sid_string = api(security, "ConvertSidToStringSidW", w.BOOL, PTR, c.POINTER(w.LPWSTR))
local_free = api(kernel, "LocalFree", PTR, PTR)


def display_sid(sid) -> str:
    text = w.LPWSTR()
    checked(sid_string(sid, c.byref(text)))
    try:
        return text.value
    finally:
        local_free(text)


class Limits(c.Structure):
    _fields_ = [
        ("process_time", c.c_longlong), ("job_time", c.c_longlong), ("flags", DWORD),
        ("min_working_set", c.c_size_t), ("max_working_set", c.c_size_t),
        ("active_limit", DWORD), ("affinity", c.c_size_t), ("priority", DWORD),
        ("scheduling", DWORD), ("io_counters", c.c_ulonglong * 6),
        ("memory", c.c_size_t * 4),
    ]


class ProcessList(c.Structure):
    _fields_ = [("assigned", DWORD), ("count", DWORD), ("ids", c.c_size_t * 256)]


class LocalPipe:
    def __init__(self):
        self.nonce = secrets.token_hex(16)
        # Duplex, first instance, byte mode, nonblocking, reject remote clients.
        self.handle = checked(create_pipe("\\\\.\\pipe\\TaomniCefQA-" + self.nonce,
                                          3 | 0x80000, 1 | 8, 1, 4096, 16384, 0, None))
        self.connected = False
        self.pending = b""
        self.ended = False

    def receive_bytes(self, expected_pid: int) -> bytes:
        if self.ended:
            return b""
        if not self.connected:
            if not connect(self.handle, None):
                error = c.get_last_error()
                if error == 536:  # ERROR_PIPE_LISTENING
                    return b""
                if error != 535:  # ERROR_PIPE_CONNECTED
                    raise c.WinError(error)
            peer = DWORD()
            checked(get_peer(self.handle, c.byref(peer)))
            require(peer.value == expected_pid, "wrong pipe peer")
            self.connected = True
        data = c.create_string_buffer(4096)
        n = DWORD()
        if not read_pipe(self.handle, data, len(data), c.byref(n), None):
            error = c.get_last_error()
            if error in (109, 233):
                self.ended = True
            elif error != 232:  # ERROR_NO_DATA
                raise c.WinError(error)
            return b""
        return data.raw[:n.value]

    def receive(self, expected_pid: int) -> list[str]:
        parts = (self.pending + self.receive_bytes(expected_pid)).split(b"\n")
        require(all(len(part) <= 512 for part in parts), "oversized supervisor message")
        self.pending = parts.pop()
        return [line.decode("ascii") for line in parts]

    def command(self, value: bytes) -> None:
        require(self.connected and not self.ended and value in {b"H", b"F", b"I", b"Q"},
                "invalid supervisor command")
        self._write(value)

    def workbench(self, packet: bytes) -> None:
        require(self.connected and not self.ended and len(packet) == 12, "invalid workbench packet")
        self._write(b"W" + packet)

    def acknowledge(self, value: bytes) -> None:
        require(self.connected and not self.ended and value in {b"N", b"G"}, "invalid engine approval")
        self._write(value)

    def approve_relay(self, ticket: bytes) -> None:
        require(self.connected and not self.ended and len(ticket) == 96
                and all(c in b"0123456789abcdef" for c in ticket), "invalid route approval")
        self._write(b"G" + ticket)

    def session(self, value: bytes) -> None:
        require(self.connected and not self.ended and 9 <= len(value) < 2056, "invalid engine command")
        self._write(value)

    def _write(self, value: bytes) -> None:
        count = DWORD()
        checked(write_pipe(self.handle, value, len(value), c.byref(count), None))
        require(count.value == len(value), "incomplete control command")

    def __enter__(self):
        return self

    def __exit__(self, *_):
        close(self.handle)


def inspect_token(pid: int) -> dict:
    # Query only job members via their documented Windows process/token APIs.
    process = _winapi.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    try:
        return inspect_process_token(process)
    finally:
        close(process)


def inspect_process_token(process: int) -> dict:
    token = HANDLE()
    try:
        checked(get_token(process, 8, c.byref(token)))  # TOKEN_QUERY
        buf = c.create_string_buffer(1024)
        count = DWORD()
        checked(get_info(token, 25, buf, len(buf), c.byref(count)))  # TokenIntegrityLevel
        sid = PTR.from_buffer(buf).value
        size = sid_count(sid)[0]
        require(0 < size <= 15, "invalid mandatory label")
        integrity = sid_rid(sid, size - 1)[0]
        app_container = DWORD()
        checked(get_info(token, 29, c.byref(app_container), 4, c.byref(count)))
        result = {"integrityRid": integrity, "restricted": bool(restricted(token)),
                  "appContainer": bool(app_container.value)}
        if app_container.value:
            checked(get_info(token, 31, buf, len(buf), c.byref(count)))  # TokenAppContainerSid
            result["containerSid"] = display_sid(PTR.from_buffer(buf).value)
            # TokenIsLessPrivilegedAppContainer is distinct from TokenIsAppContainer.
            lpac = DWORD()
            if get_info(token, 46, c.byref(lpac), 4, c.byref(count)):
                result["lpac"] = bool(lpac.value)
            else:
                result["lpacQueryError"] = c.get_last_error()
        return result
    finally:
        if token.value:
            close(token)


class Job:
    """Suspend before the first instruction, attach, then resume the owner."""
    def __init__(self):
        require(c.sizeof(Limits) == 144, "x64 Windows job layout required")
        self.handle = checked(create_job(None, None))
        self.process = None
        self.pid = None
        limits = Limits(flags=KILL_ON_JOB_CLOSE)
        try:
            checked(set_job(self.handle, 9, c.byref(limits), c.sizeof(limits)))
        except BaseException:
            close(self.handle)
            raise

    def launch(self, executable: Path, cwd: Path, environment: dict) -> None:
        require(self.process is None, "owner already started")
        info = subprocess.STARTUPINFO()
        process, thread, pid, _ = _winapi.CreateProcess(
            str(executable), subprocess.list2cmdline([str(executable)]), None, None, False,
            CREATE_SUSPENDED | CREATE_NO_WINDOW, environment, str(cwd), info,
        )
        self.process, self.pid = process, pid
        try:
            checked(assign(self.handle, process))
            require(self.members() == {pid}, "initial job ownership mismatch")
            require(resume(thread) == 1, "resume did not release the single suspension")
        except BaseException:
            _winapi.TerminateProcess(process, 91)
            raise
        finally:
            close(thread)

    def members(self) -> set[int]:
        members = ProcessList()
        checked(query_job(self.handle, 3, c.byref(members), c.sizeof(members), None))
        require(members.assigned == members.count <= 256, "incomplete job census")
        return set(members.ids[:members.count])

    def exit_status(self) -> int | None:
        if _winapi.WaitForSingleObject(self.process, 0) == _winapi.WAIT_TIMEOUT:
            return None
        return _winapi.GetExitCodeProcess(self.process)

    def wait_empty(self, timeout: float = 5) -> None:
        deadline = time.monotonic() + timeout
        while True:
            members = self.members()
            # TerminateJobObject can remove the final PID before the retained
            # owner handle is signalled. A caller may read the exit code as
            # soon as this returns. Never infer it from an empty PID list.
            if not members and (self.process is None or self.exit_status() is not None):
                return
            remaining = deadline - time.monotonic()
            require(remaining > 0, "owned job still has live processes" if members
                    else "owned job owner has not finished exiting")
            time.sleep(min(remaining, 0.01))

    def terminate(self) -> None:
        checked(terminate_job(self.handle, 92))
        self.wait_empty()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        try:
            if self.members():
                self.terminate()
            elif self.process is not None:
                self.wait_empty()
        finally:
            if self.process:
                close(self.process)
            close(self.handle)
