"""Blank-only control below the real desktop owner. No navigation operation."""
from __future__ import annotations

import ctypes
import json
import os
from pathlib import Path
import select
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import time

import broker_scope
import service_view
import windowless_frame
import zygote_scope
import control
import control_diagnostics as diagnostics
import offline_profile
import offline_traffic
from control_clock import Clock
from control_history import History
from control_loss import owned_entry
from control_targets import terminate
from sandbox_observer import CLIENT, HOST, RUNTIME, environment, loopback_only, processes, require

STATE = control.STATE


def checkpoint(report: dict, phase: str) -> None:
    require(phase in ("blank", "closed", "lost", "died") and report["fixtureReleased"] is False,
            "invalid owner control")
    data = json.dumps(report, sort_keys=True).encode("ascii")
    require(0 < len(data) < 1024**2, "oversized owner observation")
    with (STATE / (phase + ".json")).open("xb") as out:
        out.write(data)
    print(phase, flush=True)


def lose_entry(process, link, clock, report):
    """Only the authenticated entry can be targeted. No caller provides a PID."""
    mode = report["mode"]
    require(mode in ("host-display-blank", "display-blank") and link.blank_only
            and process.poll() is None and process.pid == link.peer == report["owner"]
            and report["pongs"] == 3 and report["fixtureReleased"] is False,
            "not an active blank entry")
    hosted = mode == "host-display-blank"
    role = "supervisor" if hosted else "browser"
    parent = os.getpid()
    started = owned_entry(process.pid, parent, HOST if hosted else CLIENT)
    for sample in report["samples"]:
        expected = [(r["pid"], r["start"], r["parent"]) for r in sample["roles"] if r["role"] == role]
        require(expected == [(process.pid, started, parent)], "changed loss target")
    clock.check()
    terminate(process.pid, (started, parent))
    clock.mark("entry-killed")
    confirm_exit(process, link, clock)


def confirm_exit(process, link, clock):
    require(process.wait(timeout=clock.remaining()) == -signal.SIGKILL, "entry did not exit by signal")
    clock.mark("exited")
    # An unrelated consumer must not keep a copy of the control link.
    watch = select.poll()
    watch.register(link.endpoint, select.POLLIN | select.POLLRDHUP)
    events = watch.poll(max(1, int(clock.remaining() * 1000)))
    require(len(events) == 1 and events[0][1] & (select.POLLHUP | select.POLLRDHUP),
            "control endpoint still live")
    require(link.endpoint.recv(1, socket.MSG_DONTWAIT) == b"", "pending message after loss")
    clock.mark("channel-lost")


def blank(link, process, history, clock, report, log):
    control.startup(report, link, history, clock, process.pid)
    # Even if an ordinary-launch sample would pass, this experiment has
    # no navigation step. Refuse it at the transport as well.
    link.blank_only = True
    table = processes()
    if report["topology"] == "host":
        entries = [pid for pid, row in table.items() if row[1] == process.pid]
        require(len(entries) == 1, "ambiguous hosted browser")
        browser = entries[0]
    else:
        browser = process.pid
        require(table[browser][1] == os.getpid(), "unknown browser parent")
    target = (browser, *table[browser][:2])
    windowless = report["mode"] in windowless_frame.MARKERS
    angle = report["mode"] == "windowless"
    if windowless or report["mode"] in ("host-display-blank", "display-blank"):
        report["serviceStart"] = service_view.await_start(history, clock, browser)
    sockets = broker_scope.Session()
    report["serviceSockets"] = sockets.observed
    for index in range(3):
        clock.heartbeat(link)
        control.take_sample(report, history, process.pid, clock, desktop_target=target)
        sample = report["samples"][-1]
        floor = report["baseline"]["filters"]
        if windowless or report["mode"] in ("host-display-blank", "display-blank"):
            sample["pidGuards"] = service_view.observe(sample, browser, floor, angle=angle, osr=windowless)
        sample["zygoteScope"] = zygote_scope.observe(sample, browser, floor)
        sockets.sample(sample, browser, floor, angle=angle)
        clock.check()
        if index < 2:
            for _ in range(5):
                history.sample()
                time.sleep(min(0.05, clock.remaining()))
    # OSR has no display and can only supply a bounded BGRA receipt. It
    # cannot stand in for a window observed via the engine-only X server.
    report["desktopBlank"] = (windowless_frame.capture(STATE, browser, report["mode"]) if windowless
                              else control.capture("blank", browser))
    report["history"] = history.receipt()
    report["decisionTraffic"] = offline_traffic.sample()
    report["startupDiagnostics"] = diagnostics.snapshot(log, STATE / "cef.log")
    require(report["requestGuards"] == [True] * 3, "unconfirmed request guard")
    require(process.poll() is None, "early engine exit")
    require(loopback_only() and offline_traffic.silent(report["decisionTraffic"]),
            "unexpected network activity")
    for i, sample in enumerate(report["samples"]):
        if ("desktop-ownership-only" not in sample["blockers"] or not control.check_owners(
                sample["roles"], report["topology"], process.pid)):
            stages = sorted(set(g.get("stage", "unattributed") for g in sample["gaps"]))
            print("Missing owner", i, "incomplete stages", stages, file=sys.stderr)
            raise ValueError("unverified engine owner")
    broker_scope.check_osr_services(report, browser)
    clock.check()
    checkpoint(report, "blank")
    # The CEF client may die while the SDK host is still answering RPC
    # heartbeats. Observe its actual exit without waiting for a close RPC.
    # No PID or fault injection request is accepted over this input.
    handle = os.pidfd_open(process.pid)
    try:
        waiting = select.select([0, handle], [], [], min(clock.remaining(), 8))[0]
        require(len(waiting) == 1, "missing or conflicting desktop action")
        if waiting == [handle]:
            require(report["mode"] in ("display-blank", *windowless_frame.MARKERS)
                    and link.blank_only and process.pid == link.peer == report["owner"]
                    and report["topology"] == "direct", "unexpected engine exit")
            clock.mark("entry-dead")
            confirm_exit(process, link, clock)
            return "died"
        require(waiting == [0] and process.poll() is None, "engine exited before request")
    finally:
        os.close(handle)
    action = os.read(0, 64)
    if action == b"entry-loss\n":
        lose_entry(process, link, clock, report)
        return "lost"
    require(action == b"close\n", "expected desktop close")
    control.stop(link, process, clock)
    return "closed"


def run(mode: str) -> None:
    require(mode in ("host", "direct", "display-blank", "host-display-blank", *windowless_frame.MARKERS) and not processes() and loopback_only(),
            "unknown owner scope")
    require(not any(k.startswith(("TAOMNI_PLUGIN_", "NEWMOB_")) for k in os.environ),
            "desktop configuration inherited by engine")
    require(os.getuid() > 0 and stat.S_ISFIFO(os.fstat(0).st_mode)
            and stat.S_ISFIFO(os.fstat(1).st_mode) and not Path("/workspace").exists()
            and not Path("/opt/desktop").exists() and not Path("/home/qa").exists()
            and not os.path.lexists("/opt/qa-activation")
            and os.statvfs(RUNTIME).f_flag & os.ST_RDONLY, "unexpected owner mount")
    os.set_inheritable(0, False)
    os.set_inheritable(1, False)
    baseline = environment()
    require(not baseline["capable"] and baseline["noNewPrivileges"]
            and ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "unsafe controller")
    for name in ("home", "config", "cache", "data", "xdg", "profile"):
        (STATE / name).mkdir(mode=0o700)
    topology = "host" if mode in ("host", "host-display-blank") else "direct"
    report = {"schema": "taomni-linux-qa-blank-owner-v6", "mode": mode, "topology": topology,
              "events": [], "samples": [], "baseline": baseline, "forcedOwnerCleanup": False,
              "offlineProfile": offline_profile.observe(), "startTraffic": offline_traffic.sample(),
              "sandboxGatePassed": False}
    require(offline_traffic.silent(report["startTraffic"]), "unexpected initial traffic")
    if mode == "host-display-blank":
        report["hostDisplayBlankControl"] = True
    elif mode in ("display-blank", *windowless_frame.MARKERS):
        # Same authenticated, blank-only, PID-guard challenge on this link.
        report["displayBlankControl"] = True
        if mode in windowless_frame.MARKERS:
            windowless_frame.isolated(mode)
            report["schema"] = windowless_frame.SCHEMAS[mode]
    clock = Clock(report)
    with tempfile.TemporaryFile(dir=STATE) as log:
        process, link, sockets = control.launch(topology, log, windowless=mode in windowless_frame.MARKERS)
        history = History(clock, sockets)
        report.update(controller=os.getpid(), owner=process.pid)
        try:
            try:
                phase = blank(link, process, history, clock, report, log)
            finally:
                link.endpoint.close()
                control.cleanup(process, report)
            report["endTraffic"] = offline_traffic.sample()
            report["endProfile"] = offline_profile.after_cleanup()
            report["finalDiagnostics"] = diagnostics.snapshot(log, STATE / "cef.log")
            code = 0 if phase == "closed" else -signal.SIGKILL
            require(not report["forcedOwnerCleanup"] and report["exitCode"] == code
                    and not report["residueBeforeCleanup"] and not report["residueAfterCleanup"]
                    and loopback_only() and offline_traffic.silent(report["endTraffic"]),
                    "unconfirmed engine shutdown")
            clock.check()
            checkpoint(report, phase)
        except (ValueError, OSError, TimeoutError, subprocess.TimeoutExpired):
            # Preserve all observed samples on refusal. This file can never be
            # used to satisfy an open or close receipt.
            if mode in windowless_frame.MARKERS:
                report["windowlessFailures"] = windowless_frame.failure_kinds(log)
                report["bufferPresent"] = os.path.lexists(STATE / "windowless.bgra")
            report.update(refused=True, failedTraffic=offline_traffic.sample(),
                          failureDiagnostics=diagnostics.snapshot(log, STATE / "cef.log"))
            with (STATE / "refused.json").open("x") as stream:
                json.dump(report, stream, sort_keys=True)
            raise


if __name__ == "__main__":
    run(*sys.argv[1:])
