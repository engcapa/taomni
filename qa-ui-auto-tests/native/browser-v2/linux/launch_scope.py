"""Inert Linux PID and parent-lifetime controls. Never called inside the browser."""
from __future__ import annotations

from collections import Counter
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

SELF = Path(__file__).resolve()
IMAGE = Path("/probe/scope-control")
PROC = Path("/proc")
CREDENTIALS = struct.Struct("iII")


def check(value, reason: str):
    if not value:
        raise ValueError(reason)


MODES = ("exit", "loss", "beforeGuard")
PR_SET_CHILD_SUBREAPER = 36


def valid(data) -> bool:
    if not isinstance(data, dict) or data.keys() != set(MODES):
        return False
    for mode, row in data.items():
        expected = {"privatePid": 2, "privateUser": 3, "privateNet": 3,
                    "innerInit": 2, "lateDepth": 1, "outerParentMatches": 3,
                    "ownerExit": 0 if mode == "exit" else -int(signal.SIGKILL),
                    "killed": 0 if mode == "beforeGuard" else 3,
                    "refusedBeforeExec": 3 if mode == "beforeGuard" else 0}
        if not isinstance(row, dict) or row != expected or any(type(v) is not int for v in row.values()):
            return False
    return True


def inspect_process(pid, parent, kind, groups, baseline):
    entry = PROC / str(pid)
    start, ppid, state = threads.identity(entry)
    check(state not in ("Z", "X") and ppid == parent and (entry / "exe").samefile(IMAGE),
          "unrelated PID or executable")
    row = dict(pid=pid, start=start, parent=parent, role="inert",
               **threads.status(entry, leader=(pid, parent)),
               **groups.describe(namespaces.read(entry), baseline))
    row["identityScope"] = namespaces.identity_scope(entry, row["privateUser"])
    row["threads"] = threads.collect(entry, row)
    check(row["threads"]["total"] == 1 and not threads.validate(row) and
          row["uidMatches"] and row["gidMatches"] and row["noNewPrivileges"] and
          not row["capable"] and row["capabilitySet"] == "none", "changed inert thread or credentials")
    early = kind == b"E"
    check(row["privateUser"] == row["privateNet"] == (kind != b"P") and
          row["privatePid"] == row["pidInit"] == early and row["pidDepth"] == 1 + early,
          "unexpected namespace membership")
    check(offline_traffic.silent(offline_traffic.sample(entry)), "traffic or missing counters")
    check(threads.identity(entry)[:2] == (start, ppid), "unstable PID")
    return row


def ready(channel: socket.socket, parent: int, stack: ExitStack):
    """Identify each sender by kernel credentials. Never trust a printed PID."""
    received = {}
    for _ in range(4):
        token, headers, flags, _ = channel.recvmsg(2, socket.CMSG_SPACE(CREDENTIALS.size))
        check(token in (b"E", b"L", b"P") and not flags and len(headers) == 1 and
              headers[0][:2] == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS), "missing sender credentials")
        pid, uid, gid = CREDENTIALS.unpack(headers[0][2])
        check(pid > 1 and pid not in (os.getpid(), *received) and (pid == parent) == (token == b"P")
              and uid == os.getuid() and gid == os.getgid(), "unrelated or repeated sender")
        handle = os.pidfd_open(pid)
        stack.callback(os.close, handle)
        received[pid] = token, handle
    check(Counter(k for k, _ in received.values()) == {b"P": 1, b"L": 1, b"E": 2},
          "missing launch comparison")
    return received


def census(entries, parent, groups, baseline):
    rows = {}
    for pid, (kind, handle) in sorted(entries.items()):
        rows[pid] = inspect_process(pid, os.getpid() if pid == parent else parent,
                                    kind, groups, baseline)
        check(not select.select([handle], [], [], 0)[0], "early exit")
    check(not namespaces.refusals(list(rows.values())), "invalid user or PID mapping")
    for ns, total in (("pid", 3), ("user", 4), ("net", 4)):
        check(len({row["namespaceGroups"][ns] for row in rows.values()}) == total, "shared namespace")
    check(len({(r["seccomp"], r["filters"]) for r in rows.values()}) == 1,
          "outer filter changed in namespace calibration")
    return rows


def run_pair(mode: str):
    check(mode in MODES, "unknown lifetime mode")
    abrupt = mode != "exit"
    early = mode == "beforeGuard"
    command = [IMAGE, "before-guard"] if early else [IMAGE]
    baseline = namespaces.read(PROC / "self")
    with ExitStack() as stack:
        reader, writer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        stack.enter_context(reader)
        stack.enter_context(writer)
        reader.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        reader.settimeout(5)
        owner = stack.enter_context(subprocess.Popen(
            command, stdin=writer, stdout=subprocess.DEVNULL, env={}, close_fds=True))
        writer.close()
        try:
            entries = ready(reader, owner.pid, stack)
            groups = namespaces.Membership()
            before = census(entries, owner.pid, groups, baseline)
            check(census(entries, owner.pid, groups, baseline) == before, "unstable census")
            if abrupt:
                signal.pidfd_send_signal(entries[owner.pid][1], signal.SIGKILL)
            else:
                check(reader.send(b"Q") == 1, "short exit command")
            result = owner.wait(timeout=5)
            check(result == (-signal.SIGKILL if abrupt else 0), "unexpected owner exit")
            killed = refused = 0
            for pid, (_, handle) in entries.items():
                if pid == owner.pid:
                    continue
                check(select.select([handle], [], [], 3)[0], "child remained after parent exit")
                status = os.waitid(os.P_PIDFD, handle, os.WEXITED | os.WNOHANG)
                check(status and status.si_pid == pid and not (PROC / str(pid)).exists(), "orphaned child")
                if early:
                    check(status.si_code == os.CLD_EXITED and status.si_status == 113,
                          "child missed owner loss before registration")
                    refused += 1
                else:
                    check(status.si_code == os.CLD_KILLED and status.si_status == signal.SIGKILL,
                          "child was not killed after registration")
                    killed += 1
        finally:
            if owner.poll() is None:
                owner.kill()
    check({int(p.name) for p in PROC.iterdir() if p.name.isdigit()} == {1, os.getpid()},
          "unexpected survivor")
    # Return measurements, without PIDs, handles or namespace inode numbers.
    children = [v for pid, v in before.items() if pid != owner.pid]
    late = next(v for v in children if entries[v["pid"]][0] == b"L")
    return {**{k: sum(v[k] for v in children) for k in ("privatePid", "privateUser", "privateNet")},
            "innerInit": sum(v["pidInit"] for v in children), "lateDepth": late["pidDepth"],
            "outerParentMatches": sum(v["parent"] == owner.pid for v in children),
            "ownerExit": result, "killed": killed, "refusedBeforeExec": refused}


def inside():
    check(SELF == Path("/probe/launch_scope.py") and not Path("/workspace").exists()
          and not Path("/opt/taomni-cef-qa").exists() and os.getuid() and os.getgid()
          and (PROC / "1/exe").readlink().name == "bwrap" and offline_traffic.silent(offline_traffic.sample()),
          "not an isolated control")
    # Only the dedicated observer in this disposable PID namespace may adopt.
    check(ctypes.CDLL(None).prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) == 0, "no child subreaper")
    evidence = {mode: run_pair(mode) for mode in MODES}
    check(offline_traffic.silent(offline_traffic.sample()), "outer traffic or missing counters")
    print(json.dumps(evidence, sort_keys=True))


def run():
    from build_candidate import CXX, ENV, FLAGS, HERE
    from distribution import digest, regular
    from nested_display import CLIENT_BASE
    from runtime_image import check_root

    with tempfile.TemporaryDirectory(prefix="taomni-scope-") as work:
        root = Path(work)
        check_root(root, executable=True)
        for name in (SELF.name, "offline_traffic.py", "role_namespaces.py", "thread_evidence.py"):
            source = HERE / name
            regular(source)
            shutil.copyfile(source, root / name)
            check(digest(source) == digest(root / name), "changed observer")
        subprocess.run([CXX, *FLAGS, "test_launch_scope.cc", "-o", root / IMAGE.name],
                       cwd=HERE, env=ENV, check=True, timeout=60)
        raw = subprocess.check_output([
            *CLIENT_BASE, "--cap-drop", "ALL", "--ro-bind", root, "/probe",
            "/usr/bin/python3", "-S", "-B", "/probe/launch_scope.py",
        ], env=ENV, timeout=30)
    result = json.loads(raw)
    check(valid(result) and not root.exists(), "invalid PID comparison or cleanup")
    return result


if __name__ == "__main__":
    check(len(sys.argv) == 1, "unexpected argument")
    if SELF.parent == Path("/probe"):
        inside()
    else:
        print(json.dumps(run(), sort_keys=True))
