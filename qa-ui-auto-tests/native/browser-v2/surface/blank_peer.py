"""Bounded blank-only native probe. Never releases the document or workbench."""
from __future__ import annotations

import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time


def require(condition, stage):
    if not condition:
        raise ValueError(stage)


def handshake(stream, root, version, report):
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
            elif line in {"launch renderer", "launch gpu", "launch storage", "launch network",
                          "launch zygote"} and stage in {"starting", "heartbeat"}:
                require(line not in {"launch gpu", "launch network"} or line not in events,
                        "repeated child")
            elif line == "blank" and stage == "starting":
                frame = root / "view.bgra"
                require(frame.is_file() and not frame.is_symlink() and frame.stat().st_nlink == 1
                        and frame.stat().st_size == 1600000 and frame.read_bytes() == b"\xff" * 1600000,
                        "missing or invalid first paint")
                frame.unlink()
                report["whitePixels"] = 400000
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
            elif line == "shutdown" and stage == "shutdown":
                stage = "finished"
            else:
                raise ValueError("unexpected control event")
            events.append(line)
        require(len(buffer) <= 128, "partial event bounds")
    require(not buffer and {"launch gpu", "launch network"} <= set(events), "incomplete role launches")


def arm_linux():
    import ctypes
    owner = os.getppid()
    if owner <= 1 or ctypes.CDLL(None).prctl(1, signal.SIGKILL, 0, 0, 0) or os.getppid() != owner:
        os._exit(119)


def cleanup(child):
    # The owned process group is separate from the Python controller and CI.
    try:
        os.killpg(child.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    child.wait(timeout=5)
    for _ in range(50):
        try:
            os.killpg(child.pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(.05)
    return False


def observe(binary, root, version, report):
    require(not list(root.iterdir()) and root.stat().st_mode & 0o777 == 0o700, "dirty profile")
    controller, peer = socket.socketpair()
    with controller, peer:
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "TMPDIR": str(root),
               "TAOMNI_CEF_QA_CHANNEL": str(peer.fileno())}
        child = subprocess.Popen([binary], cwd=root, env=env, start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL, pass_fds=(peer.fileno(),),
                                 preexec_fn=arm_linux if sys.platform == "linux" else None)
        peer.close()
        report["spawned"] = True
        try:
            handshake(controller, root, version, report)
            require(child.wait(timeout=5) == 0, "nonzero exit")
            controller.settimeout(1)
            require(controller.recv(1) == b"", "extra events")
        finally:
            report["exitBeforeCleanup"] = child.poll()
            report["groupReaped"] = cleanup(child)
        require(report["groupReaped"], "unreaped child")


if __name__ == "__main__":
    # Linux only, inside a fresh bubblewrap mount and network namespace.
    result = {}
    try:
        require(sys.platform == "linux" and os.getuid() != 0 and len(sys.argv) == 2
                and Path("/proc/1/exe").readlink().name == "bwrap"
                and set(socket.if_nameindex()) == {(1, "lo")}, "missing offline boundary")
        observe(Path("/opt/taomni-cef-qa/taomni_cef_qa"), Path("/work"), sys.argv[1], result)
        result["ok"] = True
    finally:
        print(json.dumps(result), flush=True)
