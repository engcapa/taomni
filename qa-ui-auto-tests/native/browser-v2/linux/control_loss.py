"""Observe loss of a QA controller or supervised entry during authenticated startup.

Runs as PID 2 in a fresh offline namespace. Never issue the fixture command.
The child waiting for a byte on a pipe is a sibling outside the test group.
"""
from __future__ import annotations

import ctypes
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from control import launch, STATE
from control_clock import Clock
from sandbox_observer import (
    CLIENT, HOST, RUNTIME, environment, identity, loopback_only, processes, require,
)


def owned_entry(pid: int, parent: int, path: str) -> int:
    entry = Path("/proc") / str(pid)
    start, owner, phase = identity(entry)
    require(owner == parent and phase not in ("X", "Z"), "wrong-entry-owner")
    require(os.readlink(entry / "exe") == path
            and os.path.samestat((entry / "exe").stat(), Path(path).lstat()), "entry-mismatch")
    require(identity(entry)[:2] == (start, owner), "entry-changed")
    return start


def child(channel, topology: str):
    """The child under test owns the outer endpoint. No other process gets a copy."""
    try:
        with tempfile.TemporaryFile(dir=STATE) as log:
            process, link, _ = launch(topology, log)
            clock = Clock({})
            link.accept("host" if topology == "host" else "client", clock=clock)
            if topology == "host":
                require(link.receive(clock.remaining()) == "engine", "missing-engine-handshake")
            clock.check()
            channel.sendall(str(process.pid).encode("ascii"))
            channel.settimeout(clock.remaining())
            require(channel.recv(16) == b"wait", "wrong-controller-instruction")
            status = process.wait(timeout=clock.remaining())
            require(status != 0, "unexpected-clean-exit")
            channel.sendall(str(status).encode("ascii"))
        os._exit(0)
    except BaseException:
        os._exit(128)


def sibling():
    reader, writer = os.pipe2(os.O_CLOEXEC)
    pid = os.fork()
    if pid == 0:
        os.close(writer)
        os.setsid()
        os._exit(0 if os.read(reader, 1) == b"Q" else 77)
    os.close(reader)
    return pid, writer, identity(Path("/proc") / str(pid))[0]


def get_processes(sentinel: int, started: int):
    table = processes()
    require(sentinel in table and table[sentinel][0] == started
            and table[sentinel][2] not in ("Z", "X"), "unrelated-sentinel-lost")
    del table[sentinel]
    return table


def wait_for_exit(sentinel: int, started: int, seconds: float):
    deadline = time.monotonic() + seconds
    statuses = {}
    while time.monotonic() < deadline:
        try:
            while True:
                child_pid, status = os.waitpid(-1, os.WNOHANG)
                if not child_pid:
                    break
                require(child_pid != sentinel, "sentinel-exited")
                statuses[child_pid] = os.waitstatus_to_exitcode(status)
        except ChildProcessError:
            pass
        current = get_processes(sentinel, started)
        if not current:
            return statuses, []
        time.sleep(0.02)
    return statuses, sorted(get_processes(sentinel, started))


def terminate(pid: int, expected: tuple[int, int]):
    descriptor = os.pidfd_open(pid)
    try:
        require(identity(Path("/proc") / str(pid))[:2] == expected, "replaced-target")
        signal.pidfd_send_signal(descriptor, signal.SIGKILL)
    finally:
        os.close(descriptor)


def exercise(report, sentinel: int, started: int):
    observer, owned = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
    topology = report["topology"]
    supervisor = os.fork()
    if supervisor == 0:
        observer.close()
        child(owned, topology)
        os._exit(129)
    owned.close()
    with observer:
        observer.settimeout(30)
        data = observer.recv(32)
        require(data.isdigit(), "missing-authenticated-startup")
        entry = int(data)
        table = get_processes(sentinel, started)
        require(table[supervisor][1] == os.getpid() and table[entry][1] == supervisor,
                "not-owned")
        host = topology == "host"
        role = HOST if host else CLIENT
        require(owned_entry(entry, supervisor, role) == table[entry][0], "entry-replaced")
        engine = entry
        if host:
            children = [pid for pid, (_, parent, _) in table.items() if parent == entry]
            require(len(children) == 1, "wrong-child-count")
            engine = children[0]
            require(owned_entry(engine, entry, CLIENT) == table[engine][0], "engine-replaced")
        action = report["action"]
        target = {"owner-loss": supervisor, "entry-loss": entry, "engine-loss": engine}[action]
        report.update(controller=supervisor, entry=entry, client=engine, target=target,
                      authenticated=True, processCount=len(table))
        since = time.monotonic()
        terminate(target, table[target][:2])
        if action != "owner-loss":
            observer.sendall(b"wait")
            report["reportedExit"] = int(observer.recv(32))
        statuses, residue = wait_for_exit(sentinel, started, 10)
        report.update(exitStatuses=statuses, exitMs=(time.monotonic() - since)*1000,
                      residueBeforeCleanup=residue)
        require(not residue, "surviving-entry")
        expected = -signal.SIGKILL if action == "owner-loss" else 0
        require(statuses.get(supervisor) == expected, "unconfirmed-controller-exit")
        if action == "owner-loss":
            require(statuses.get(entry) == -signal.SIGKILL, "unconfirmed-parent-death")
        elif action == "entry-loss":
            require(report.get("reportedExit") == -signal.SIGKILL, "entry-termination-not-observed")
        else:
            require(report.get("reportedExit") == 120, "host-did-not-report-engine-loss")


def check_harness():
    """Exercise the pidfd refusal and sibling guard with two inert forked children."""
    require(not processes() and loopback_only() and not Path(RUNTIME).exists(), "unsafe-selfcheck")
    sentinel, release, started = sibling()
    first, close, birth = sibling()
    try:
        try:
            terminate(first, (birth + 1, os.getpid()))
        except ValueError as error:
            require(str(error) == "replaced-target", "unexpected-pidfd-rejection")
        else:
            raise ValueError("stale-target-accepted")
        entries = get_processes(sentinel, started)
        require(entries[first][:2] == (birth, os.getpid()), "unexpected-inert-child")
        terminate(first, entries[first][:2])
        statuses, residue = wait_for_exit(sentinel, started, 4)
        require(not residue and statuses == {first: -signal.SIGKILL}, "inert-child-did-not-exit")
        os.write(release, b"Q")
        require(os.waitpid(sentinel, 0) == (sentinel, 0), "sibling-lost")
        require(not processes(), "selfcheck-residue")
    finally:
        os.close(close)
        os.close(release)
    print("Rejected stale PID. Exact child exited. Unrelated sibling survived.", flush=True)


def main(topology: str, action: str):
    require(topology in ("direct", "host") and action in ("owner-loss", "entry-loss", "engine-loss")
            and not (topology == "direct" and action == "engine-loss"), "unknown-control")
    require(loopback_only() and not processes() and os.getuid() > 0, "wrong-context")
    require(not Path("/workspace").exists() and not Path("/sdk").exists()
            and os.statvfs(RUNTIME).f_flag & os.ST_RDONLY, "wrong-mount")
    baseline = environment()
    require(baseline["noNewPrivileges"] and not baseline["capable"], "wrong-privileges")
    require(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "needs-subreaper")
    for directory in ("home", "config", "cache", "data", "xdg", "profile"):
        (STATE / directory).mkdir(mode=0o700)
    report = dict(topology=topology, action=action, baseline=baseline, authenticated=False,
                  unrelatedSurvived=False, fixtureReleased=False, scope="authenticated-startup")
    sentinel, release, started = sibling()
    try:
        exercise(report, sentinel, started)
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        report["failure"] = str(error)[:96] if isinstance(error, ValueError) else type(error).__name__
    try:
        report["residue"] = sorted(get_processes(sentinel, started))
        os.write(release, b"Q")
        report["unrelatedSurvived"] = os.waitpid(sentinel, 0) == (sentinel, 0)
    finally:
        os.close(release)
    report["onlyLoopback"] = loopback_only()
    print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main(*sys.argv[1:])
