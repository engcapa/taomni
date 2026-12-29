"""One bounded Linux CEF control session inside an otherwise empty PID namespace."""
from __future__ import annotations

import ctypes
import json
import os
from pathlib import Path
import re
import secrets
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

from control_clock import Clock
from control_history import History
from x11_surface import capture
from sandbox_observer import (
    CLIENT, HOST, RUNTIME, environment, identity, loopback_only, observe, processes, require,
)


STATE = Path("/run/taomni-cef-qa")
CREDENTIALS = struct.Struct("3i")


class Link:
    """AF_UNIX socketpair, credentials per packet and fresh counters per connection."""

    def __init__(self, endpoint: socket.socket, peer: int):
        self.endpoint = endpoint
        self.peer = peer
        self.session = ""
        self.outgoing = 0
        self.incoming = 0

    def read(self, timeout: float) -> str:
        self.endpoint.settimeout(timeout)
        packet, records, flags, _ = self.endpoint.recvmsg(
            160, socket.CMSG_SPACE(CREDENTIALS.size), socket.MSG_CMSG_CLOEXEC)
        require(packet and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC)
                and len(records) == 1, "bad-packet")
        level, kind, credential = records[0]
        require((level, kind) == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS)
                and len(credential) == CREDENTIALS.size
                and CREDENTIALS.unpack(credential) == (self.peer, os.getuid(), os.getgid()), "wrong-peer")
        return packet.decode("ascii")

    def write(self, packet: str):
        self.endpoint.settimeout(1)
        require(self.endpoint.send(packet.encode("ascii")) == len(packet), "short-write")

    def accept(self, role: str, *, clock=None):
        if clock is None:
            clock = Clock({})
        hello = self.read(clock.remaining())
        require(role in ("host", "client") and re.fullmatch("QA1/" + role + "/[0-9a-f]{32}", hello),
                "incorrect-hello")
        peer = hello.rsplit("/", 1)[1]
        mine = secrets.token_hex(16)
        require(mine != peer, "duplicate-challenge")
        clock.check()
        self.write("QA1/owner/" + mine)
        clock.check(written="challenge")
        self.session = peer + mine + "/"
        require(self.receive(clock.remaining()) == "accepted", "unacknowledged-session")

    def receive(self, timeout: float) -> str:
        packet = self.read(timeout)
        header = self.session + str(self.incoming + 1) + "/"
        require(self.session and packet.startswith(header), "stale-packet")
        self.incoming += 1
        return packet[len(header):]

    def send(self, event: str):
        require(self.session and event in ("ping", "close", "fixture"), "unsupported-command")
        self.outgoing += 1
        self.write(self.session + str(self.outgoing) + "/" + event)


def display_environment(env) -> dict:
    require("WAYLAND_SOCKET" not in env, "unexpected-display-descriptor")
    if "WAYLAND_DISPLAY" in env:
        require(env["WAYLAND_DISPLAY"] == "/run/bv2-wayland" and "DISPLAY" not in env
                and "XAUTHORITY" not in env, "unexpected-wayland-environment")
        return {"WAYLAND_DISPLAY": env["WAYLAND_DISPLAY"], "XDG_SESSION_TYPE": "wayland",
                "GDK_BACKEND": "wayland"}
    require(re.fullmatch(r":[1-9][0-9]{1,4}", env.get("DISPLAY", ""))
            and env.get("XAUTHORITY") == "/etc/qa-xauth", "unexpected-x11-environment")
    return {"DISPLAY": env["DISPLAY"], "XAUTHORITY": "/etc/qa-xauth"}


def launch(topology: str, log):
    executable = HOST if topology == "host" else CLIENT
    owner, child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
    with child:
        for endpoint in (owner, child):
            endpoint.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        sockets = {os.readlink(f"/proc/self/fd/{ep.fileno()}") for ep in (owner, child)}
        env = {
            "HOME": str(STATE / "home"), "XDG_RUNTIME_DIR": str(STATE / "xdg"),
            "XDG_CONFIG_HOME": str(STATE / "config"), "XDG_CACHE_HOME": str(STATE / "cache"),
            "XDG_DATA_HOME": str(STATE / "data"), **display_environment(os.environ),
            "LANG": "C.UTF-8",
            "FONTCONFIG_FILE": "/etc/qa-fonts.conf",
            "TAOMNI_CEF_QA_CHANNEL": str(child.fileno()),
        }
        process = subprocess.Popen(
            [executable], env=env, cwd=RUNTIME, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=log, close_fds=True, pass_fds=(child.fileno(),), start_new_session=True,
        )
    return process, Link(owner, process.pid), sockets


def check_owners(rows: list, topology: str, pid: int) -> bool:
    owners = [record for record in rows if record["role"] == "supervisor"]
    browsers = [record for record in rows if record["role"] == "browser"]
    if len(browsers) != 1:
        return False
    if topology == "host":
        return (len(owners) == 1 and owners[0]["pid"] == pid and owners[0]["parent"] == os.getpid()
                and owners[0]["inheritedControl"] and browsers[0]["parent"] == pid)
    return (not owners and browsers[0]["pid"] == pid and browsers[0]["parent"] == os.getpid()
            and browsers[0]["inheritedControl"])


def startup(report, link: Link, history: History, clock: Clock, pid: int):
    """Do not queue pings while the CEF UI thread is still initializing."""
    hosted = report["topology"] == "host"
    link.accept("host" if hosted else "client", clock=clock)
    clock.mark("accepted")
    expected = (["engine"] if hosted else []) + ["initialized", "blank"]
    while expected:
        history.sample()
        try:
            event = link.receive(min(clock.remaining(), 0.05))
        except TimeoutError:
            continue
        clock.check()
        require(event == expected.pop(0), "unexpected-startup-event")
        clock.mark(event)
        if event == "engine":
            history.bind_control(report["topology"], pid)


def take_sample(report: dict, history: History, pid: int, sockets: set[str], clock: Clock):
    history.sample()
    topology = report["topology"]
    sample = observe(report["baseline"], sockets, topology, history.channels)
    rows = sample["roles"]
    if not check_owners(rows, topology, pid):
        sample["blockers"].append("control-owner-mismatch")
    sample["blockers"].extend(history.check_final(rows))
    sample["ms"] = clock.elapsed()
    report["samples"].append(sample)
    clock.check()


def stop(link: Link, process, clock: Clock):
    clock.send(link, "close")
    clock.mark("close-sent")
    require(link.receive(clock.remaining()) == "stopped", "unexpected-stop-event")
    clock.mark("stopped")
    require(process.wait(timeout=clock.remaining()) == 0, "unsuccessful-shutdown")
    clock.mark("exited")


def admit(report: dict) -> bool:
    samples = report["samples"]
    return (report["blankWindow"] and not report["frames"]["blank"]["marker"]
            and len(samples) == 3 and all(not row["blockers"] for row in samples)
            and report["pongs"] == 3 and not report.get("lateCommand"))


def session(report, process, link: Link, sockets: set[str], clock: Clock, history: History):
    report["phase"] = "starting"
    startup(report, link, history, clock, process.pid)
    report["phase"] = "checking"
    for number in range(3):
        clock.heartbeat(link)
        take_sample(report, history, process.pid, sockets, clock)
        if "WAYLAND_DISPLAY" in os.environ:
            # No X11 capture, no invisible fallback and no fixture authorization
            # from a callback alone. Native surface verification is still open.
            report["samples"][-1]["blockers"].append("wayland-surface-unverified")
        elif number == 0:
            roles = report["samples"][-1]["roles"]
            owners = [row["pid"] for row in roles if row["role"] == "browser"]
            if len(owners) == 1:
                frame = capture("blank", owners[0])
                report["frames"]["blank"] = frame
                report["blankWindow"] = frame["observed"]
                clock.check()
        if number < 2:
            for _ in range(5):
                history.sample()
                time.sleep(min(clock.remaining(), 0.05))
    report["phase"] = "deciding"
    if admit(report):
        report["phase"] = "loading"
        # The client accepts exactly one built-in document. There is no URL argument.
        clock.send(link, "fixture")
        clock.mark("fixture-sent")
        require(link.receive(clock.remaining()) == "script", "missing-script")
        clock.mark("script")
        clock.heartbeat(link)
        previous = report["frames"]["blank"]
        current = capture("fixture", previous["owner"], previous)
        report["frames"]["fixture"] = current
        clock.check()
        require(current["observed"] and current["marker"], "fixture-pixels")
        clock.mark("pixels")
    report["phase"] = "closing"
    stop(link, process, clock)
    report["phase"] = "closed"


def reap(seconds: float) -> list:
    until = time.monotonic() + seconds
    while True:
        try:
            while os.waitpid(-1, os.WNOHANG)[0]:
                pass
        except ChildProcessError:
            pass
        remaining = processes()
        if not remaining or time.monotonic() >= until:
            return sorted(remaining)
        time.sleep(0.05)


def cleanup(process, report):
    if process.poll() is None:
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=3)
            report["forcedOwnerCleanup"] = True
    report["exitCode"] = process.returncode
    report["residueBeforeCleanup"] = reap(4)
    for pid, (start, _, phase) in processes().items():
        if phase == "Z":
            continue
        try:
            fd = os.pidfd_open(pid)
            try:
                require(identity(Path("/proc") / str(pid))[0] == start, "pid-replaced")
                signal.pidfd_send_signal(fd, signal.SIGKILL)
            finally:
                os.close(fd)
        except ProcessLookupError:
            pass
    report["residueAfterCleanup"] = reap(4)


def main(topology: str):
    require(topology in ("host", "direct") and not processes() and loopback_only(), "invalid-harness")
    require(os.getuid() != 0 and not Path("/workspace").exists() and not Path("/sdk").exists()
            and os.statvfs(RUNTIME).f_flag & os.ST_RDONLY, "unexpected-filesystem")
    baseline = environment()
    require(not baseline["capable"] and baseline["noNewPrivileges"], "unsafe-controller")
    require(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "missing-subreaper")
    for name in ("home", "config", "cache", "data", "xdg", "profile"):
        (STATE / name).mkdir(mode=0o700)
    report = {"topology": topology, "events": [], "baseline": baseline, "samples": [],
              "frames": {}, "blankWindow": False, "forcedOwnerCleanup": False, "onlyLoopback": True}
    clock = Clock(report)
    history = History(clock)
    with tempfile.TemporaryFile(dir=STATE) as log:
        process, link, sockets = launch(topology, log)
        report.update(controller=os.getpid(), owner=process.pid)
        try:
            session(report, process, link, sockets, clock, history)
        except (ValueError, OSError, subprocess.SubprocessError) as error:
            report["failure"] = str(error)[:128] if isinstance(error, ValueError) else type(error).__name__
        finally:
            report["controlMs"] = clock.elapsed()
            report["history"] = history.receipt()
            link.endpoint.close()
            cleanup(process, report)
            report["onlyLoopback"] = loopback_only()
            report["includingCleanupMs"] = clock.elapsed()
        log.seek(0)
        data = log.read(128 * 1024)
        path = STATE / "cef.log"
        try:
            with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW), "rb") as log_file:
                data += log_file.read(128 * 1024)
        except OSError:
            pass
        # Keep redacted fixed diagnostics, never child command lines or random challenges.
        report["diagnostics"] = [token for token in (
            "controller refused", "client refused", "supervisor refused", "No usable sandbox",
            "Operation not permitted", "Check failed", "Missing X server", "error while loading",
            "Failed to move to new namespace", "GPU process", "FATAL",
        ) if token.encode() in data]
    print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main(sys.argv[1])
