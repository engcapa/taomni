"""Keep credentials and native display clients out of the CEF box."""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time

import nested_display as nested
from sandbox_observer import require

ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
SINK = Path(__file__).resolve().with_name("sink.py")


def evidence(root, mode, parent):
    if mode != "x11":
        return nested.inspect(root, mode, parent), nested.bindings(root, mode)
    runtime = root / "runtime"
    auth = runtime / "outer"
    require((runtime / "ready").read_text().strip() == "x11" and not (runtime / "wayland-qa").exists()
            and auth.lstat().st_uid == os.getuid() and auth.lstat().st_mode & 0o777 == 0o600
            and not auth.is_symlink() and 0 < auth.stat().st_size <= 4096, "invalid X11 seat")
    path = root / "x11/X94"
    pid = int((runtime / "Xvfb.pid").read_text())
    peer = nested.check_peer(path, pid, parent)
    peer["sha256"] = (runtime / "Xvfb.hash").read_text().strip()
    require(peer["sha256"] == nested.digest(Path("/usr/bin/Xvfb")), "X11 image")
    return (dict(backend=mode, seat="Xvfb", renderer="Xvfb", peers={"Xvfb": peer}),
            ["--ro-bind", str(path), "/tmp/.X11-unix/X94", "--ro-bind", str(auth), "/etc/qa-xauth",
             "--setenv", "DISPLAY", ":94", "--setenv", "XAUTHORITY", "/etc/qa-xauth"])


def terminate(process):
    if process.poll() is None:
        process.kill()
    process.wait(timeout=5)


@contextmanager
def display(mode, weston, log, report):
    with tempfile.TemporaryDirectory(prefix="cef158-seat-") as scratch:
        root = Path(scratch)
        for path in ("runtime", "x11"):
            (root / path).mkdir(mode=0o700)
        cmd = nested.server_command(root, mode, iris_weston=weston)
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=log, stderr=log, env=ENV) as server:
            try:
                deadline = time.monotonic() + 20
                while time.monotonic() < deadline and server.poll() is None:
                    if (root / "runtime/ready").is_file():
                        break
                    time.sleep(.05)
                first, mounts = evidence(root, mode, server.pid)
                report["seat"] = first
                client = [*nested.CLIENT_BASE, "--cap-drop", "ALL", "--ro-bind", SINK, "/sink.py",
                          "--perms", "0700", "--dir", "/run/qa", "--setenv", "XDG_RUNTIME_DIR", "/run/qa",
                          "--setenv", "HOME", "/tmp", "--setenv", "NO_AT_BRIDGE", "1",
                          "--setenv", "GDK_BACKEND", "wayland" if mode == "wayland" else "x11",
                          *mounts, "/usr/bin/python3", "-I", "-B", "/sink.py", mode]
                with subprocess.Popen(client, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=log, env=ENV) as sink:
                    try:
                        def send(pixels):
                            require(sink.poll() is None and "nativeFrame" not in report, "missing or duplicate sink")
                            sink.stdin.write(pixels)
                            sink.stdin.flush()
                            require(select.select([sink.stdout], [], [], 4)[0], "display timeout")
                            reply = json.loads(sink.stdout.readline(1024))
                            require(reply["mapped"] is True and reply["afterPaint"] >= 0
                                    and reply["backend"] == mode and (reply["width"], reply["height"]) == (800, 500)
                                    and reply["sha256"] == hashlib.sha256(pixels).hexdigest()
                                    and evidence(root, mode, server.pid)[0] == first, "wrong native paint")
                            report["nativeFrame"] = reply

                        yield send
                        require(sink.poll() is None, "early sink exit")
                        output, _ = sink.communicate(timeout=6)
                        if "nativeFrame" in report:
                            require(sink.returncode == 0 and output == b"closed\n", "native window failed to close")
                            report["windowClosed"] = True
                        else:
                            require(report["exit"] != 0 and sink.returncode == 0 and output == b"withheld\n",
                                    "unexpected empty frame")
                            report["frameWithheld"] = True
                    finally:
                        terminate(sink)
                require(server.poll() is None and evidence(root, mode, server.pid)[0] == first,
                        "changed display owner")
                server.communicate(b"stop\n", timeout=10)
                require(server.returncode == 0, "display shutdown")
                report["seatClosed"] = True
            finally:
                terminate(server)
                weston_log = root / "runtime/weston.log"
                if weston_log.is_file() and not weston_log.is_symlink():
                    with weston_log.open("rb") as stream:
                        log.write(stream.read(128 * 1024))
