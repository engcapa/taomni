"""Bounded blank-only native probe. Never releases the document or workbench."""
from __future__ import annotations

import json
import os
import re
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time


def require(condition, stage):
    if not condition:
        raise ValueError(stage)


def handshake(stream, root, version, report, snapshot=None, trace=None):
    deadline = time.monotonic() + 25
    events = report["events"] = []
    buffer = bytearray()
    stage = "bootstrap"
    pongs = 0
    while stage != "finished":
        remaining = deadline - time.monotonic()
        require(remaining > 0, "timeout")
        stream.settimeout(min(remaining, 3) if stage == "heartbeat" else remaining)
        data = stream.recv(1024)
        require(data, "channel closed early")
        buffer.extend(data)
        while b"\n" in buffer:
            message, _, buffer = buffer.partition(b"\n")
            line = message.decode("ascii")
            require(len(events) < 64 and 0 < len(line) <= 128, "event bounds")
            if line == "bootstrap " + version and stage == "bootstrap":
                stage = "starting"
            elif re.fullmatch(r"service-key [0-9]{1,20}", line) and stage in {"starting", "refused"}:
                report["refusedServiceKey"] = int(line.split()[1])
                stage = "refused"
                continue
            elif stage == "starting" and (line in {"created", "loaded-blank", "nonwhite"} or
                    re.fullmatch(r"view-size \d{1,6} \d{1,6}", line)):
                require(line not in events, "duplicate page event")
            elif line == "publish-error" or re.fullmatch(r"renderer-exit \d{1,3} -?\d{1,10}|load-error -?\d{1,10}", line):
                events.append(line)
                raise ValueError("renderer or navigation failed")
            elif line in {"launch renderer", "launch gpu", "launch storage", "launch network",
                          "launch zygote"} and stage in {"starting", "heartbeat"}:
                require(line not in {"launch gpu", "launch network"} or line not in events,
                        "repeated child")
            elif line in {"refused switch", "refused unsandboxed", "refused type",
                          "refused network", "refused storage", "refused storage-empty"} or re.fullmatch(
                              r"launch other-[a-z-]{1,20}", line):
                events.append(line)
                if line == "refused unsandboxed":
                    stage = "refused"
                    continue
                raise ValueError("refused child")
            elif line == "blank" and stage == "starting":
                frame = root / "view.bgra"
                require(frame.is_file() and not frame.is_symlink() and frame.stat().st_nlink == 1
                        and frame.stat().st_size == 1600000 and frame.read_bytes() == b"\xff" * 1600000,
                        "missing or invalid first paint")
                frame.unlink()
                report["whitePixels"] = 400000
                if snapshot:
                    report["sandbox"] = snapshot()
                stage = "heartbeat"
                stream.sendall(b"H" + bytes(12))
            elif line == "heartbeat" and stage == "heartbeat":
                pongs += 1
                if pongs < 3:
                    time.sleep(0.25)
                    stream.sendall(b"H" + bytes(12))
                else:
                    stage = "closing"
                    stream.sendall(b"Q" + bytes(12))
            elif line == "closed" and stage == "closing":
                stage = "shutdown"
            elif line == "loop-ended" and stage == "shutdown" and sys.platform == "darwin":
                require("loop-ended" not in events, "duplicate shutdown signal")
            elif line == "shutdown" and stage == "shutdown":
                stage = "finished"
            else:
                raise ValueError("unexpected control event")
            events.append(line)
            if trace:
                report.setdefault('eventMs', []).append(round((time.monotonic() - trace.start) * 1000))
                if line == 'blank' or line == 'heartbeat':
                    trace.helpers()
                if line == 'loop-ended':
                    trace.sample(stream)
        require(len(buffer) <= 128, "partial event bounds")
    require(not buffer and {"launch gpu", "launch network", "launch renderer",
                           "created", "loaded-blank", "view-size 800 500"} <= set(events),
            "incomplete role or page evidence")


def arm_linux():
    import ctypes
    owner = os.getppid()
    if owner <= 1 or ctypes.CDLL(None).prctl(1, signal.SIGKILL, 0, 0, 0) or os.getppid() != owner:
        os._exit(119)


def cleanup(child):
    # The owned process group is separate from the Python controller and CI.
    try:
        os.killpg(child.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    child.wait(timeout=5)
    for _ in range(50):
        if sys.platform == "darwin":
            groups = subprocess.check_output(["/bin/ps", "-axo", "pgid="], timeout=2)
            if str(child.pid).encode() not in groups.split():
                return True
            time.sleep(.05)
            continue
        try:
            os.killpg(child.pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(.05)
    return False


def diagnostic_sites(data):
    # Retain Chromium source sites only. Messages can contain paths and profile data.
    sites = re.findall(rb":(?:FATAL|ERROR):(?:[a-zA-Z0-9_./-]*/)?([a-zA-Z0-9_-]{1,64}\.(?:cc|mm|c|h))[:(](\d{1,6})", data)
    return list(dict.fromkeys((name + b":" + line).decode("ascii") for name, line in sites))[:24]


def observer(controller, peer):
    # Imports are exclusively from the read-only observer mount and stdlib.
    sys.path.insert(0, "/observer")
    import control_channels
    import sandbox_observer
    baseline = sandbox_observer.environment()
    channels = control_channels.pair(controller, peer)

    def snapshot():
        sample = sandbox_observer.observe(baseline, channels, "direct")
        # Preserve the old observer's conservative driver rule separately
        # from the CPU / hardware graphics result. No policy waiver here.
        return {"baselineFilters": baseline["filters"],
                "processCount": sample["processCount"], "blockers": sample["blockers"],
                "roles": sample["roles"], "gaps": sample["gaps"]}
    return snapshot


def observe(binary, root, version, report, *, linux_observer=False):
    require(not list(root.iterdir()) and root.stat().st_mode & 0o777 == 0o700, "dirty profile")
    controller, peer = socket.socketpair()
    with controller, peer, tempfile.TemporaryFile(dir=root) as errors:
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "TMPDIR": str(root),
               "TAOMNI_CEF_QA_CHANNEL": str(peer.fileno())}
        snapshot = None
        if linux_observer:
            snapshot = observer(controller, peer)
            env.pop("PATH")
        child = subprocess.Popen([binary], cwd=root, env=env, start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                 stderr=errors, pass_fds=(peer.fileno(),),
                                 preexec_fn=arm_linux if sys.platform == "linux" else None)
        peer.close()
        report["spawned"] = True
        trace = None
        if sys.platform == "darwin":
            from mac_trace import Trace
            trace = Trace(child, root, report)
        try:
            handshake(controller, root, version, report, snapshot, trace)
            require(child.wait(timeout=5) == 0, "nonzero exit")
            controller.settimeout(1)
            require(controller.recv(1) == b"", "extra events")
        finally:
            try:
                child.wait(timeout=1)
            except subprocess.TimeoutExpired:
                pass
            report["exitBeforeCleanup"] = child.poll()
            if trace:
                trace.finish()
            report["groupReaped"] = cleanup(child)
            report["exitAfterCleanup"] = child.returncode
            errors.seek(0)
            data = errors.read(262144)
            log = root / "cef.log"
            if log.is_file() and not log.is_symlink() and log.stat().st_nlink == 1:
                with log.open("rb") as stream:
                    data += stream.read(262144)
            report["markers"] = re.findall(r"TAO_TRACE [a-zA-Z0-9= -]+|(?:Teardown|SessionEnding|SIGTERM shutdown) watchdog expired[^\n]{0,96}", data.decode(errors="replace"))
            report["errorSites"] = diagnostic_sites(data)
            report["errors"] = [category for category in (
                "NSInvalidArgumentException", "NSInternalInconsistencyException",
                "NSRangeException", "NSGenericException", "uncaught exception",
                "Check failed", "Terminating app", "EXC_BAD_ACCESS",
            ) if category.encode() in data]
        require(report["groupReaped"], "unreaped child")


if __name__ == "__main__":
    # Linux only, inside a fresh bubblewrap mount and network namespace.
    result = {}
    try:
        require(sys.platform == "linux" and os.getuid() != 0 and len(sys.argv) == 2
                and Path("/proc/1/exe").readlink().name == "bwrap"
                and set(socket.if_nameindex()) == {(1, "lo")}, "missing offline boundary")
        observe(Path("/opt/taomni-cef-qa/taomni_cef_qa"), Path("/work"), sys.argv[1], result,
                linux_observer=True)
        result["ok"] = True
    finally:
        print(json.dumps(result), flush=True)
