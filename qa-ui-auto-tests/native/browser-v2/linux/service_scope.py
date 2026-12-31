"""Kernel comparison for the signed Linux client's inert service guardian."""
from __future__ import annotations

from contextlib import ExitStack
import ctypes
import json
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile

import offline_traffic
import role_namespaces as namespaces
import thread_evidence as threads


PROC = Path("/proc")
SELF = Path(__file__).resolve()
IMAGE = Path("/opt/taomni-cef-qa/taomni_cef_qa")
CREDENTIALS = struct.Struct("3i")
MODES = ("exit", "kill-owner", "kill-guardian", "kill-service")


def check(value, why):
    if not value:
        raise ValueError(why)


def held(entry: Path, service: int):
    """Check the one kernel handle, not the mutable title or the service argv."""
    handles = entry / "fd"
    check([p.name for p in handles.iterdir()] == ["3"]
          and os.readlink(handles / "3") == "anon_inode:[pidfd]", "unexpected guardian descriptors")
    with (entry / "fdinfo/3").open("rb") as stream:
        data = stream.read(1024)
    matches = [line.split() for line in data.splitlines() if line.startswith(b"Pid:")]
    check(len(data) < 1024 and matches == [[b"Pid:", str(service).encode()]], "guardian PID mismatch")


def tasks(parent: int, guard: int, service: int) -> dict:
    rows = {}
    baseline = namespaces.read(PROC / "self")
    floor = threads.status(PROC / "self")["filters"]
    for pid, ppid in ((parent, os.getpid()), (guard, parent), (service, guard)):
        entry = PROC / str(pid)
        before = threads.identity(entry)
        check(before[1] == ppid and before[2] not in ("X", "Z") and (entry / "exe").samefile(IMAGE),
              "unexpected service image")
        row = threads.status(entry, leader=(pid, ppid))
        current = namespaces.read(entry)
        check(all((current[x] != baseline[x]) == (pid != parent) for x in ("user", "net"))
              and (current["pid"] != baseline["pid"]) == (pid == service)
              and row["pidInit"] == (pid == service) and row["pidDepth"] == 1 + (pid == service)
              and namespaces.identity_scope(entry, pid != parent) == ("controller" if pid == parent else "single"),
              "unexpected service namespaces")
        row.update(pid=pid, parent=ppid, role="inert", start=before[0])
        row["threads"] = threads.collect(entry, row)
        check(not row["capable"] and row["uidMatches"] and row["gidMatches"] and row["noNewPrivileges"]
              and row["filters"] == floor + (pid == guard) and row["threads"]["total"] == 1
              and not threads.validate(row) and offline_traffic.silent(offline_traffic.sample(entry)),
              "unsafe service credentials")
        if pid == guard:
            held(entry, service)
        check(threads.identity(entry)[:2] == before[:2] and current == namespaces.read(entry),
              "changed service identity")
        rows[pid] = before[0], current
    check(all(rows[guard][1][key] != rows[service][1][key] for key in ("pid", "user", "net")),
          "shared guardian namespace")
    return rows


def valid(data) -> bool:
    return (isinstance(data, dict) and data == dict(zip(MODES, [61, -9, 99, 137], strict=True))
            and all(type(code) is int for code in data.values()))


def one(mode: str):
    with ExitStack() as stack:
        outside, inside = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        stack.enter_context(outside)
        stack.enter_context(inside)
        outside.settimeout(5)
        outside.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        owner = stack.enter_context(subprocess.Popen([IMAGE], stdin=inside, env={}, close_fds=True))
        inside.close()
        try:
            tag, data, flags, _ = outside.recvmsg(2, socket.CMSG_SPACE(CREDENTIALS.size))
            check(tag == b"I" and not flags and len(data) == 1
                  and data[0][:2] == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS), "missing service")
            service, uid, gid = CREDENTIALS.unpack(data[0][2])
            check(uid == os.getuid() and gid == os.getgid() and service > 1, "wrong sender")
            guard = threads.identity(PROC / str(service))[1]
            check(len({os.getpid(), owner.pid, service, guard}) == 4 and guard > 1, "missing guardian")
            pids = (owner.pid, guard, service)
            before = tasks(*pids)
            handles = {}
            for pid in pids:
                handles[pid] = os.pidfd_open(pid)
                stack.callback(os.close, handles[pid])
            check(tasks(*pids) == before, "service replaced")
            if mode == "exit":
                check(outside.send(b"Q") == 1, "short close request")
            else:
                target = {"kill-owner": owner.pid, "kill-service": service, "kill-guardian": guard}[mode]
                signal.pidfd_send_signal(handles[target], signal.SIGKILL)
            code = owner.wait(timeout=5)
            check(code == dict(zip(MODES, [61, -signal.SIGKILL, 99, 128 + signal.SIGKILL], strict=True))[mode],
                  "exit status was lost")
            adopted = {"exit": (), "kill-service": (), "kill-owner": (guard, service),
                       "kill-guardian": (service,)}[mode]
            for pid in (guard, service):
                fd = handles[pid]
                check(select.select([fd], [], [], 3)[0], "guardian or service survived")
                if pid in adopted:
                    status = os.waitid(os.P_PIDFD, fd, os.WEXITED | os.WNOHANG)
                    check(status and status.si_pid == pid and status.si_code == os.CLD_KILLED
                          and status.si_status == signal.SIGKILL, "uncertain adopted child")
                check(not (PROC / str(pid)).exists(), "unreaped service")
        finally:
            if owner.poll() is None:
                owner.kill()
    check({int(p.name) for p in PROC.iterdir() if p.name.isdigit()} == {1, os.getpid()}, "unexpected survivor")
    return code


def inside():
    check(os.getppid() == 1 and not Path("/workspace").exists() and os.getuid() and os.getgid()
          and (PROC / "1/exe").readlink().name == "bwrap" and offline_traffic.silent(offline_traffic.sample())
          and [p for p in IMAGE.parent.iterdir()] == [IMAGE]
          and os.statvfs(IMAGE).f_flag & os.ST_RDONLY, "not an isolated inert control")
    check(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "subreaper unavailable")
    result = {mode: one(mode) for mode in MODES}
    check(offline_traffic.silent(offline_traffic.sample()), "outer traffic or missing counter")
    print(json.dumps(result, sort_keys=True))


def run():
    from build_candidate import CXX, ENV, FLAGS, HERE
    from distribution import digest, regular
    from nested_display import CLIENT_BASE
    from runtime_image import check_root

    with tempfile.TemporaryDirectory(prefix="taomni-inert-") as work:
        root = Path(work)
        check_root(root, executable=True)
        for name in (SELF.name, "offline_traffic.py", "role_namespaces.py", "thread_evidence.py"):
            source = HERE / name
            regular(source)
            shutil.copyfile(source, root / name)
            check(digest(source) == digest(root / name), "changed observer")
        binary = root / "inert"
        subprocess.run([CXX, *FLAGS, "test_service_guard.cc", "-o", binary],
                       cwd=HERE, env=ENV, check=True, timeout=60)
        raw = subprocess.check_output([
            *CLIENT_BASE, "--cap-drop", "ALL", "--ro-bind", root, "/probe",
            "--ro-bind", binary, IMAGE, "/usr/bin/python3", "-S", "-B", "/probe/service_scope.py",
        ], env=ENV, timeout=30)
    result = json.loads(raw)
    check(valid(result) and not root.exists(),
          "incomplete guard calibration")
    return result


if __name__ == "__main__":
    check(len(sys.argv) == 1, "unexpected argument")
    if SELF.parent == Path("/probe"):
        inside()
    else:
        print(json.dumps(run(), sort_keys=True))
