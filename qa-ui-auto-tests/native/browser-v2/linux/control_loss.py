"""Exercise authenticated loss, deadline and close cases on an offline CEF runtime.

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

import control_outcomes as outcomes
import offline_traffic
import offline_profile
from control_channels import read_packet
from control import launch, STATE, stop
from control_clock import Clock
from control_scenarios import (
    STOPPED_CLIENT_LOSSES, STOPPED_LOSSES, actions, expect_expiry, expected_proof,
    needs_blank, target_role,
)
from control_targets import pause_entry, terminate
import control_spawn_check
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


def child(channel, topology: str, action: str, observer: int):
    """No other process gets a copy of this controller's CEF endpoint."""
    stage = "launch"
    try:
        with tempfile.TemporaryFile(dir=STATE) as log:
            clock = Clock({"events": []})
            process, link, _ = launch(topology, log)
            stage = "identity"
            started = owned_entry(process.pid, os.getpid(), HOST if topology == "host" else CLIENT)
            stage = "hello"
            link.accept("host" if topology == "host" else "client", clock=clock)
            proof = ["accepted"]
            if topology == "host":
                stage = "engine"
                require(link.receive(clock.remaining()) == "engine", "missing-engine-handshake")
                proof.append("engine")
            if needs_blank(action):
                for expected in ("initialized", "blank"):
                    stage = expected
                    event = link.receive(clock.remaining())
                    require(event == expected, "wrong-ready-stage")
                    proof.append(event)
                stage = "heartbeat"
                clock.heartbeat(link)
                require(clock.report["requestGuards"] == [True], "missing-request-guard")
                proof.append("pong")
            clock.check()
            stage = "ready"
            channel.settimeout(clock.remaining())
            outcomes.write(channel, [process.pid, proof])
            stage = "instruction"
            require(read_packet(channel, observer, clock.remaining()) == "wait", "wrong-controller-instruction")
            expiry = {}
            if action.endswith("-stall"):
                stage = "stall"
                expiry = expect_expiry(action, link, clock)
                terminate(process.pid, (started, os.getpid()))
                status = process.wait(timeout=4)
            elif action.startswith("blank-close"):
                stage = "close"
                stop(link, process, clock)
                status = process.returncode
            else:
                stage = "exit"
                status = process.wait(timeout=clock.remaining())
            require(clock.report["fixtureReleased"] is False, "unexpected-command")
            stage = "result"
            outcomes.write(channel, [status, expiry])
        os._exit(0)
    except BaseException as error:
        try:
            outcomes.refused(channel, stage, error)
        finally:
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


def exercise(report, sentinel: int, started: int):
    observer, owned = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
    topology = report["topology"]
    for endpoint in (observer, owned):
        endpoint.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
    observer_pid = os.getpid()
    supervisor = os.fork()
    if supervisor == 0:
        observer.close()
        child(owned, topology, report["action"], observer_pid)
        os._exit(129)
    owned.close()
    with observer:
        entry, proof = outcomes.receive(observer, supervisor)
        action = report["action"]
        require(type(entry) is int and entry > 2 and proof == expected_proof(topology, action),
                "missing-authenticated-startup")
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
        target = {"controller": supervisor, "entry": entry, "client": engine}[target_role(action)]
        report.update(controller=supervisor, entry=entry, client=engine, target=target, proof=proof,
                      authenticated=True, processCount=len(table))
        since = time.monotonic()
        if action.endswith("-stall"):
            pause_entry(target, table[target][:2])
            report["paused"] = True
        elif not action.startswith("blank-close"):
            if action in STOPPED_LOSSES:
                # Preserve the ordinary live controls. In these *additional*
                # controls no entry thread can consume HUP before reparenting.
                require(target == supervisor, "wrong-stopped-target")
                count = pause_entry(entry, table[entry][:2], group=True)
                require(owned_entry(entry, supervisor, role) == table[entry][0], "entry-replaced")
                report.update(stoppedEntry=entry, stoppedThreads=count)
            elif action in STOPPED_CLIENT_LOSSES:
                # Stop only CEF. Losing the small host directly and losing
                # its controller must each terminate this second hop.
                require(host and target in (entry, supervisor), "wrong-client-stop-target")
                count = pause_entry(engine, table[engine][:2], group=True)
                require(owned_entry(engine, entry, CLIENT) == table[engine][0], "engine-replaced")
                require(owned_entry(entry, supervisor, HOST) == table[entry][0], "entry-replaced")
                report.update(stoppedClient=engine, stoppedThreads=count)
            terminate(target, table[target][:2])
        if target != supervisor:
            require(observer.send(b"wait") == 4, "short-instruction")
            status, expiry = outcomes.receive(observer, supervisor)
            require(type(status) is int and isinstance(expiry, dict)
                    and expiry.keys() <= {"timeout", "expiryMs"}, "unexpected-response")
            report.update(reportedExit=status, **expiry)
        statuses, residue = wait_for_exit(sentinel, started, 10)
        report.update(exitStatuses=statuses, exitMs=(time.monotonic() - since)*1000,
                      residueBeforeCleanup=residue)
        require(not residue, "surviving-entry")
        expected = -signal.SIGKILL if target == supervisor else 0
        require(statuses.get(supervisor) == expected, "unconfirmed-controller-exit")
        if action in STOPPED_CLIENT_LOSSES:
            require(statuses.get(engine) == -signal.SIGKILL, "unconfirmed-client-parent-death")
        if target == supervisor:
            require(statuses.get(entry) == -signal.SIGKILL, "unconfirmed-parent-death")
        elif action.startswith("blank-close"):
            require(report["reportedExit"] == 0, "unclean-close")
        elif target == entry:
            require(report["reportedExit"] == -signal.SIGKILL, "entry-termination-not-observed")
        else:
            require(report["reportedExit"] == 120, "host-did-not-report-engine-loss")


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
        require(pause_entry(first, entries[first][:2], group=True) == 1, "inert-child-not-stopped")
        terminate(first, entries[first][:2])
        statuses, residue = wait_for_exit(sentinel, started, 4)
        require(not residue and statuses == {first: -signal.SIGKILL}, "inert-child-did-not-exit")
        control_spawn_check.check(sentinel, started)
        os.write(release, b"Q")
        require(os.waitpid(sentinel, 0) == (sentinel, 0), "sibling-lost")
        require(not processes(), "selfcheck-residue")
    finally:
        os.close(close)
        os.close(release)
    print("Rejected stale PID. Exact child exited. Unrelated sibling survived.", flush=True)


def main(topology: str, action: str):
    require(action in actions(topology), "unknown-control")
    require(loopback_only() and not processes() and os.getuid() > 0, "wrong-context")
    require(not Path("/workspace").exists() and not Path("/sdk").exists()
            and os.statvfs(RUNTIME).f_flag & os.ST_RDONLY, "wrong-mount")
    baseline = environment()
    require(baseline["noNewPrivileges"] and not baseline["capable"], "wrong-privileges")
    require(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "needs-subreaper")
    for directory in ("home", "config", "cache", "data", "xdg", "profile"):
        (STATE / directory).mkdir(mode=0o700)
    report = dict(topology=topology, action=action, baseline=baseline, authenticated=False,
                  unrelatedSurvived=False, fixtureReleased=False,
                  scope="blank-and-heartbeat" if needs_blank(action) else "authenticated-startup")
    report["offlineProfile"] = offline_profile.observe()
    report["startTraffic"] = offline_traffic.sample()
    require(offline_traffic.silent(report["startTraffic"]), "nonempty-network")
    sentinel, release, started = sibling()
    try:
        exercise(report, sentinel, started)
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        report["failure"] = str(error)[:96] if isinstance(error, ValueError) else type(error).__name__
        # Keep the first census even when every process exits immediately
        # afterwards. Reaping an orphan never repairs an unsuccessful trial.
        first = sorted(get_processes(sentinel, started))
        statuses, remaining = wait_for_exit(sentinel, started, 4)
        report["failureObservation"] = dict(first=first, exits=statuses, remaining=remaining)
    try:
        report["residue"] = sorted(get_processes(sentinel, started))
        os.write(release, b"Q")
        report["unrelatedSurvived"] = os.waitpid(sentinel, 0) == (sentinel, 0)
    finally:
        os.close(release)
    report["onlyLoopback"] = loopback_only()
    report["endTraffic"] = offline_traffic.sample()
    report["endProfile"] = offline_profile.after_cleanup()
    print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main(*sys.argv[1:])
