"""Provision dedicated software-composited Linux controls without sharing a desktop."""
from __future__ import annotations

from contextlib import contextmanager
import os
from pathlib import Path
import re
import socket
import stat
import struct
import subprocess
import tempfile
import time

from distribution import digest, regular, require
from sandbox_observer import identity


SERVER = Path(__file__).resolve().with_name("nested_xdg.sh")
MODES = ("xwayland", "wayland")
WAYLAND = "/run/bv2-wayland"


CLIENT_BASE = [
    "/usr/bin/bwrap", "--unshare-all", "--new-session", "--die-with-parent", "--clearenv",
    "--ro-bind", "/usr", "/usr",
    "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
    "--symlink", "usr/bin", "/bin", "--symlink", "usr/sbin", "/sbin",
    "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
    "--dir", "/etc", "--ro-bind", "/etc/ld.so.cache", "/etc/ld.so.cache",
    "--ro-bind", "/etc/fonts", "/etc/fonts", "--setenv", "LANG", "C.UTF-8",
    "--dir", "/tmp/.X11-unix", "--dir", "/opt",
]


def server_command(work: Path, mode: str, *, iris_weston: Path | None = None) -> list[str]:
    modes = (*MODES, "x11") if iris_weston is not None else MODES
    require(mode in modes and os.getuid() > 0, "unknown compositor or privileged user")
    runtime = ["--ro-bind", "/usr", "/usr"]
    # Same optional, extracted Debian packages as the WebKit display controls.
    # The CEF process uses the original system library tree in a separate namespace.
    override = os.environ.get("BV2_QA_USR")
    # A host without overlay support can mount the standalone Weston 13
    # runtime into the server alone. A configured nested display never
    # enables the separate Iris-only X11 path.
    extracted = os.environ.get("BV2_QA_WESTON_USR")
    if iris_weston is None and extracted is not None:
        require(not override, "ambiguous display runtime")
        iris_weston = Path(extracted)
    if iris_weston is not None:
        require(iris_weston.is_absolute() and iris_weston.resolve() == iris_weston
                and (iris_weston / "bin/weston").is_file(), "missing isolated Weston")
        if mode != "x11":
            runtime.extend(["--ro-bind", str(iris_weston), "/opt/west"])
    elif override:
        path = Path(override)
        require(path.is_absolute() and path.resolve() == path
                and (path / "lib/x86_64-linux-gnu").is_dir(), "invalid Debian display runtime")
        runtime = ["--overlay-src", "/usr", "--overlay-src", override, "--ro-overlay", "/usr"]
    command = [
        "/usr/bin/bwrap", "--clearenv", "--unshare-all", "--die-with-parent", "--new-session",
        "--cap-drop", "ALL", *runtime, "--symlink", "usr/bin", "/bin",
        "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
        "--symlink", "usr/sbin", "/sbin", "--proc", "/proc", "--dev", "/dev",
        "--tmpfs", "/tmp", "--tmpfs", "/run", "--tmpfs", "/home", "--dir", "/home/qa",
        "--bind", str(work / "runtime"), "/run/qa",
        "--bind", str(work / "x11"), "/tmp/.X11-unix", "--ro-bind", str(SERVER), "/opt/qa.sh",
        "--setenv", "HOME", "/home/qa", "--setenv", "PATH", "/usr/bin:/bin",
        "--setenv", "LANG", "C.UTF-8", "--setenv", "NO_AT_BRIDGE", "1",
        "--perms", "0700", "--dir", "/run/session", "--setenv", "XDG_RUNTIME_DIR", "/run/session", "--chdir", "/home/qa",
    ]
    for folder in ("block", "bus", "class", "dev", "devices"):
        command.extend(["--dir", "/sys/" + folder])
    for name in ("ld.so.cache", "passwd", "group", "fonts", "xdg", "alternatives"):
        command.extend(["--ro-bind", "/etc/" + name, "/etc/" + name])
    return [*command, "dbus-run-session", "--", "env", "XDG_RUNTIME_DIR=/run/qa", "bash", "/opt/qa.sh", mode]


def check_peer(path: Path, expected: int, parent: int) -> dict:
    """Bind the socket to the exact descendant even across PID namespaces."""
    info = path.lstat()
    require(path.resolve() == path and stat.S_ISSOCK(info.st_mode)
            and info.st_uid == os.getuid(), "untrusted display socket")
    with socket.socket(socket.AF_UNIX) as endpoint:
        endpoint.settimeout(3)
        endpoint.connect(str(path))
        pid, uid, gid = struct.unpack("3i", endpoint.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    require(pid > 1 and (uid, gid) == (os.getuid(), os.getgid()), "wrong peer")
    entry = Path("/proc") / str(pid)
    start, owner, phase = identity(entry)
    local = [row.split()[1:] for row in (entry / "status").read_text().splitlines()
             if row.startswith("NSpid:")]
    require(len(local) == 1 and len(local[0]) > 1 and int(local[0][0]) == pid
            and int(local[0][-1]) == expected and phase not in ("Z", "X"), "wrong display identity")
    ancestor = owner
    for _ in range(12):
        if ancestor <= 1 or ancestor == parent:
            break
        ancestor = identity(Path("/proc") / str(ancestor))[1]
    require(ancestor == parent and identity(entry)[:2] == (start, owner)
            and os.path.samestat(info, path.lstat()), "foreign or changed display")
    return {"pid": pid, "namespacePid": expected, "start": start, "socketInode": info.st_ino}


def inspect(work: Path, mode: str, parent: int) -> dict:
    directory = work / "runtime"
    require(mode in MODES and (directory / "ready").read_text().strip() == mode, "wrong display")
    peers = {"weston": directory / "wayland-qa", "Xvfb": work / "x11/X94"}
    if mode == "xwayland":
        peers["Xwayland"] = work / "x11/X95"
        authority = directory / "client"
        auth = regular(authority)
        require(0 < auth.st_size <= 4096 and auth.st_uid == os.getuid()
                and not auth.st_mode & 0o077, "untrusted client authorization")
    else:
        require(not any(os.path.lexists(p) for p in (work / "x11/X95", directory / "client")),
                "X11 fallback on Wayland")
    report = {}
    for binary, peer in peers.items():
        image = (directory / (binary + ".hash")).read_text().strip()
        number = int((directory / (binary + ".pid")).read_text())
        require(re.fullmatch("[0-9a-f]{64}", image) and number > 1, "missing display evidence")
        report[binary] = {"sha256": image, **check_peer(peer, number, parent)}
    return {"backend": mode, "seat": "Xvfb", "renderer": "pixman", "peers": report,
            "interfacesSha256": digest(directory / "interfaces")}


def bindings(work: Path, mode: str) -> list[str]:
    require(mode in MODES, "unknown nested backend")
    if mode == "wayland":
        return ["--ro-bind", str(work / "runtime/wayland-qa"), WAYLAND,
                "--setenv", "WAYLAND_DISPLAY", WAYLAND]
    return ["--ro-bind", str(work / "x11/X95"), "/tmp/.X11-unix/X95",
            "--ro-bind", str(work / "runtime/client"), "/etc/qa-xauth",
            "--setenv", "DISPLAY", ":95", "--setenv", "XAUTHORITY", "/etc/qa-xauth"]


@contextmanager
def isolated_display(mode: str, monitor=None):
    with tempfile.TemporaryDirectory(prefix="taomni-nested-", dir="/tmp") as temp:
        work = Path(temp)
        unit = work / "runtime"
        for folder in (unit, work / "x11"):
            folder.mkdir(mode=0o700)
        command = server_command(work, mode)
        if monitor is not None:
            require(mode == "wayland", "observer requires Wayland")
            slot = command.index("dbus-run-session")
            command[slot:slot] = monitor.mounts()
        with tempfile.TemporaryFile() as log, subprocess.Popen(
                command, stdin=subprocess.PIPE, stdout=log, stderr=log,
                env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"}) as process:
            try:
                deadline = time.monotonic() + 60
                while time.monotonic() < deadline and process.poll() is None:
                    if (unit / "ready").is_file() and (unit / "ready").stat().st_size > 0:
                        break
                    time.sleep(0.1)
                require(process.poll() is None and (unit / "ready").is_file(), "compositor not ready")
                first = inspect(work, mode, process.pid)
                if monitor is not None:
                    monitor.attach(first["peers"]["weston"], deadline - time.monotonic())
                    require(time.monotonic() < deadline and process.poll() is None,
                            "compositor readiness deadline")
                yield bindings(work, mode), first
                require(process.poll() is None and inspect(work, mode, process.pid) == first,
                        "changed compositor")
                process.communicate(b"stop\n", timeout=15)
                require(process.returncode == 0, "compositor did not stop")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=10)


if __name__ == "__main__":
    for backend in MODES:
        with isolated_display(backend) as (_, proof):
            print(proof, flush=True)
