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
import stat
import subprocess
import sys
import tempfile
import time

import control_diagnostics as diagnostics
import offline_traffic
import offline_profile
from control_channels import pair, read_packet
from control_clock import Clock
from control_spawn import entry_guard
from control_history import History
from control_review import permit_fixture as admit
from x11_surface import capture
from sandbox_observer import (
    CLIENT, HOST, RUNTIME, environment, identity, loopback_only, observe, processes, require,
)


STATE = Path("/run/taomni-cef-qa")


class Link:
    """AF_UNIX socketpair, credentials per packet and fresh counters per connection."""

    def __init__(self, endpoint: socket.socket, peer: int):
        self.endpoint = endpoint
        self.peer = peer
        self.session = ""
        self.blank_only = False
        self.outgoing = 0
        self.incoming = 0

    def read(self, timeout: float) -> str:
        return read_packet(self.endpoint, self.peer, timeout)

    def write(self, packet: str):
        self.endpoint.settimeout(1)
        require(self.endpoint.send(packet.encode("ascii")) == len(packet), "short-write")

    def accept(self, role: str, *, clock=None, gpu_order=False, display_blank=False,
               hosted_display=False):
        flags = (gpu_order, display_blank, hosted_display)
        require(all(type(flag) is bool for flag in flags) and sum(flags) <= 1
                and (role == "client" or not (gpu_order or display_blank))
                and (role == "host" or not hosted_display)
                and not self.session, "invalid-handshake")
        self.blank_only = any(flags)
        if clock is None:
            clock = Clock({})
        hello = self.read(clock.remaining())
        require(role in ("host", "client") and re.fullmatch("QA2/" + role + "/[0-9a-f]{32}", hello),
                "incorrect-hello")
        peer = hello.rsplit("/", 1)[1]
        mine = secrets.token_hex(16)
        require(mine != peer, "duplicate-challenge")
        clock.check()
        if hosted_display:
            prefix, expected = "QA2/host-pid/", "host-display-blank"
        elif display_blank:
            prefix, expected = "QA2/pid-blank/", "display-blank"
        elif gpu_order:
            prefix, expected = "QA2/gpu-order/", "gpu-order-blank"
        else:
            prefix, expected = "QA2/owner/", "accepted"
        self.write(prefix + mine)
        clock.check(written="challenge")
        self.session = peer + mine + "/"
        require(self.receive(clock.remaining()) == expected, "unacknowledged-session")

    def receive(self, timeout: float) -> str:
        packet = self.read(timeout)
        header = self.session + str(self.incoming + 1) + "/"
        require(self.session and packet.startswith(header), "stale-packet")
        self.incoming += 1
        return packet[len(header):]

    def send(self, event: str):
        require(self.session and event in ("ping", "close", "fixture")
                and not (self.blank_only and event == "fixture"), "unsupported-command")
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


def launch(topology: str, log, *, windowless: bool = False):
    if windowless:
        import windowless_frame
        require(topology == 'direct', 'wrong windowless topology')
        windowless_frame.isolated()
    executable = HOST if topology == "host" else CLIENT
    owner, child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
    with child:
        for endpoint in (owner, child):
            endpoint.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        sockets = pair(owner, child)
        env = {
            "HOME": str(STATE / "home"), "XDG_RUNTIME_DIR": str(STATE / "xdg"),
            "XDG_CONFIG_HOME": str(STATE / "config"), "XDG_CACHE_HOME": str(STATE / "cache"),
            "XDG_DATA_HOME": str(STATE / "data"), **({} if windowless else display_environment(os.environ)),
            "LANG": "C.UTF-8",
            # Keep per-launch desktop preferences in memory. Do not load
            # the user's dconf backend or depend on a session settings bus.
            "GSETTINGS_BACKEND": "memory",
            "FONTCONFIG_FILE": "/etc/qa-fonts.conf",
            "TAOMNI_CEF_QA_CHANNEL": str(child.fileno()),
        }
        process = subprocess.Popen(
            [executable], env=env, cwd=RUNTIME, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=log, close_fds=True, pass_fds=(child.fileno(),), start_new_session=True,
            preexec_fn=entry_guard(),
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
    if "hostDisplayBlankControl" in report:
        require(hosted and report["hostDisplayBlankControl"] is True
                and not {"displayBlankControl", "gpuOrderControl"}.intersection(report), "invalid-comparison")
        link.accept("host", clock=clock, hosted_display=True)
        clock.mark("host-display-blank")
    elif "displayBlankControl" in report:
        require(not hosted and report["displayBlankControl"] is True
                and "gpuOrderControl" not in report, "invalid-comparison")
        link.accept("client", clock=clock, display_blank=True)
        clock.mark("display-blank")
    elif "gpuOrderControl" in report:
        require(not hosted and report["gpuOrderControl"] is True, "invalid-comparison")
        link.accept("client", clock=clock, gpu_order=True)
        clock.mark("gpu-order-blank")
    else:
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


def take_sample(report: dict, history: History, pid: int, clock: Clock, *, desktop_target=None):
    history.sample()
    topology = report["topology"]
    sample = observe(report["baseline"], history.channels, topology, history.namespaces,
                     desktop_target=desktop_target)
    rows = sample["roles"]
    if not check_owners(rows, topology, pid):
        sample["blockers"].append("control-owner-mismatch")
    # Mapping and thread checks take time. Repeat the cheap census afterwards
    # so a process that died during inspection cannot pass on the earlier one.
    history.sample()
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


def session(report, process, link: Link, clock: Clock, history: History, log):
    report["phase"] = "starting"
    startup(report, link, history, clock, process.pid)
    report["phase"] = "checking"
    if "seatProof" in report:
        # Outside observer to controller only. Any copy in the supervised
        # tree is an unexpected endpoint under the normal descriptor rules.
        seat = os.readlink("/proc/self/fd/0")
        require(seat not in history.channels, "duplicate-seat-channel")
        history.channels[seat] = "observer"
    for number in range(3):
        clock.heartbeat(link)
        take_sample(report, history, process.pid, clock)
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
    if "seatProof" in report:
        import weston_live
        with socket.socket(fileno=os.dup(0)) as reader:
            report["seatProof"] = weston_live.observe(report, clock.start, reader)
        clock.check()
    report["history"] = history.receipt()
    report["onlyLoopback"] = loopback_only()
    report["startupDiagnostics"] = diagnostics.snapshot(log, STATE / "cef.log")
    report["decisionTraffic"] = offline_traffic.sample()
    if not {"gpuOrderControl", "displayBlankControl"}.intersection(report) and admit(report):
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


def main(topology: str, *extra: str):
    require(not extra or (topology == "direct" and extra in (("gpu-order-blank",), ("display-blank",))),
            "invalid-control")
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
    if stat.S_ISSOCK(os.fstat(0).st_mode):
        require("WAYLAND_DISPLAY" in os.environ, "unexpected-seat-channel")
        os.set_inheritable(0, False)
        report["seatProof"] = {"state": "unverified"}
    if extra:
        report["displayBlankControl" if extra == ("display-blank",) else "gpuOrderControl"] = True
    report["offlineProfile"] = offline_profile.observe()
    report["startTraffic"] = offline_traffic.sample()
    require(offline_traffic.silent(report["startTraffic"]), "nonempty-network")
    clock = Clock(report)
    with tempfile.TemporaryFile(dir=STATE) as log:
        process, link, sockets = launch(topology, log)
        history = History(clock, sockets)
        report.update(controller=os.getpid(), owner=process.pid)
        try:
            session(report, process, link, clock, history, log)
        except (ValueError, OSError, subprocess.SubprocessError) as error:
            report["failure"] = str(error)[:128] if isinstance(error, ValueError) else type(error).__name__
        finally:
            report["controlMs"] = clock.elapsed()
            report["history"] = history.receipt()
            link.endpoint.close()
            cleanup(process, report)
            report["onlyLoopback"] = loopback_only()
            report["endTraffic"] = offline_traffic.sample()
            report["endProfile"] = offline_profile.after_cleanup()
            report["includingCleanupMs"] = clock.elapsed()
        report["finalDiagnostics"] = diagnostics.snapshot(log, STATE / "cef.log")
        report["diagnostics"] = diagnostics.tokens(report["finalDiagnostics"])
    print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main(*sys.argv[1:])
