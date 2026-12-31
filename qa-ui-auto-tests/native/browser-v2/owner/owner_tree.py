"""Bind one private app to its kernel credentials, window and process tree."""
from __future__ import annotations

from contextlib import ExitStack
import os
from pathlib import Path
import re
import select
import signal
import socket
import struct
import subprocess
import time

import build_owner  # load the sibling Linux observer modules
from control_channels import CREDENTIALS, discard_handles, read_packet
from distribution import require
from thread_evidence import identity, namespace


PROC = Path("/proc")


def credentials(channel: socket.socket) -> int:
    channel.settimeout(35)
    _, records, flags, _ = channel.recvmsg(64, socket.CMSG_SPACE(CREDENTIALS.size),
                                            socket.MSG_PEEK | socket.MSG_CMSG_CLOEXEC)
    require(not discard_handles(records) and len(records) == 1
            and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC), "unexpected owner channel")
    level, kind, data = records[0]
    require((level, kind, len(data)) == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS, CREDENTIALS.size),
            "missing desktop credentials")
    pid, uid, gid = CREDENTIALS.unpack(data)
    require(pid > 1 and uid == os.getuid() != 0 and gid == os.getgid() != 0
            and read_packet(channel, pid, 2) == "desktop", "unexpected desktop")
    return pid


def inner(pid: int) -> list[int]:
    lines = (PROC / str(pid) / "status").read_text().splitlines()
    fields, = [line.split()[1:] for line in lines if line.startswith("NSpid:")]
    values = [int(field) for field in fields]
    require(1 <= len(values) <= 33 and values[0] == pid and min(values) > 0, "invalid PID mapping")
    return values


def descendant(pid: int, root: int):
    for _ in range(8):
        if pid <= 1:
            return False
        pid = identity(PROC / str(pid))[1]
        if pid == root:
            return True
    return False


def window(pid: int) -> dict | None:
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "DISPLAY": os.environ["QA_DESKTOP_SCREEN"],
           "XAUTHORITY": os.environ["QA_DESKTOP_AUTH"]}
    def output(tool, *arguments):
        return subprocess.check_output(["/usr/bin/" + tool, *arguments], env=env, timeout=3,
                                       stderr=subprocess.DEVNULL, encoding="utf-8", errors="replace")

    return x_window(pid, output)


def x_window(pid: int, output) -> dict | None:
    tree = output("xwininfo", "-root", "-tree")
    matches = re.findall(r'^\s+(0x[0-9a-f]+) "Taomni": \("taomni" "Taomni"\)\s+(\d+)x(\d+)[+-]',
                         tree, re.MULTILINE)
    if len(matches) != 1:
        return None
    wid, width, height = matches[0]
    owner = output("xprop", "-id", wid, "_NET_WM_PID").strip()
    if ("Map State: IsViewable" not in output("xwininfo", "-id", wid)
            or owner != f"_NET_WM_PID(CARDINAL) = {pid}" or int(width) < 800 or int(height) < 500):
        return None
    return {"width": int(width), "height": int(height), "ownerMatched": True, "viewable": True}


def stopped(fd: int, deadline: float) -> bool:
    watch = select.poll()
    watch.register(fd, select.POLLIN)
    return bool(watch.poll(max(0, int(1000 * (deadline - time.monotonic())))))


def pinned(stack: ExitStack, pid: int) -> int:
    fd = os.pidfd_open(pid)
    stack.callback(os.close, fd)
    require(not stopped(fd, 0), "process already gone")
    return fd


def desktop(stack: ExitStack, channel: socket.socket, root: int, binary: Path, home: Path, *, seat=None) -> tuple:
    pid = credentials(channel)
    fd = pinned(stack, pid)
    entry = PROC / str(pid)
    start = identity(entry)
    vector = inner(pid)
    require(descendant(pid, root) and (entry / "exe").samefile(binary)
            and len(vector) == len(inner(os.getpid())) + 1
            and all(namespace(entry, n) != namespace(PROC / "self", n)
                    for n in ("user", "pid", "net")), "unowned desktop")
    deadline = time.monotonic() + 32
    while time.monotonic() < deadline:
        require(not stopped(fd, 0), "desktop died before window")
        # Let GTK connect first. Closing the last X11 connection can reset
        # an X server and invalidate a socket bind-mounted into this namespace.
        profile = home / "data" / build_owner.PROFILE
        view = None
        if profile.is_dir():
            view = seat.window(pid) if seat is not None else window(vector[-1])
        if view:
            require(identity(entry)[:2] == start[:2] and (entry / "exe").samefile(binary)
                    and profile.resolve() == profile and not (home / "data/com.taomni.app").exists()
                    and "libcef.so" not in (entry / "maps").read_text(), "changed desktop")
            return pid, fd, view
        time.sleep(0.1)
    raise ValueError("missing visible QA main window")


def descendants(pid: int) -> dict[int, tuple]:
    """Resolve parent links from stat. Linux can omit /proc/*/task/*/children.

    Inspect only the numeric start time, state and parent before selecting
    the pidfd-bound subtree. Never retain information on unrelated tasks.
    """
    by_parent = {}
    for entry in PROC.iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            start, parent, state = identity(entry)
        except (FileNotFoundError, ProcessLookupError):
            continue
        by_parent.setdefault(parent, []).append((int(entry.name), start, state))
    tree, queue = {}, [pid]
    while queue:
        parent = queue.pop()
        for child, start, phase in by_parent.get(parent, []):
            require(child != pid and child not in tree and len(tree) < 127, "unbounded process tree")
            require(phase not in ("Z", "X"), "exited descendant")
            tree[child] = (start, parent)
            queue.append(child)
    return tree


def contained(stack: ExitStack, channel: socket.socket, desktop_pid: int,
              *, sdk_runtime: Path | None = None) -> tuple[int, int]:
    """One pidfd from the authenticated desktop. A numeric PID alone is not a lease."""
    channel.settimeout(50)
    capacity = socket.CMSG_SPACE(CREDENTIALS.size) + socket.CMSG_SPACE(4)
    packet, records, flags, _ = channel.recvmsg(32, capacity, socket.MSG_CMSG_CLOEXEC)
    handles, senders = [], []
    for level, kind, data in records:
        if (level, kind) == (socket.SOL_SOCKET, socket.SCM_RIGHTS):
            for (handle,) in struct.iter_unpack("i", data[:len(data) // 4 * 4]):
                stack.callback(os.close, handle)
                handles.append(handle)
        elif (level, kind) == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS):
            senders.append(data)
    require(packet == b"contained" and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC)
            and len(records) == 2 and len(handles) == 1
            and senders == [CREDENTIALS.pack(desktop_pid, os.getuid(), os.getgid())],
            "missing contained process credentials")
    fd, = handles
    require(not os.get_inheritable(fd) and not stopped(fd, 0)
            and os.readlink(f"/proc/self/fd/{fd}") == "anon_inode:[pidfd]", "expected live pidfd")
    _, value = next(line.split() for line in Path(f"/proc/self/fdinfo/{fd}").read_text().splitlines()
                    if line.startswith("Pid:"))
    pid = int(value)
    root = PROC / str(pid)
    desktop = PROC / str(desktop_pid)
    require(pid > 1 and identity(root)[1] == desktop_pid, "unexpected launch parent")
    require(os.getpgid(pid) == pid, "uncontained group leader")
    if sdk_runtime is None:
        require((root / "exe").samefile(desktop / "root/usr/bin/bwrap"), "unverified isolation executable")
    else:
        require((root / "exe").samefile(sdk_runtime / "taomni_cef_host_qa")
                and (root / "exe").samefile(desktop / "root/opt/input/images/taomni_cef_host_qa")
                and "libcef.so" not in (root / "maps").read_text(), "unexpected SDK host")
    require(len(inner(pid)) == len(inner(desktop_pid)) and not stopped(fd, 0),
            "stale launcher identity")
    return pid, fd

def track(stack: ExitStack, desktop_pid: int, binary: Path, runtime: Path,
          blank: dict, root: int, lease: int) -> tuple[list[int], dict]:
    """Track all descendants of the reserved host group, including new sessions."""
    require(not stopped(lease, 0) and identity(PROC / str(root))[1] == desktop_pid,
            "contained launcher exited")
    rows = descendants(root)
    tree = {root, *rows}
    handles = [lease]
    for pid, owner in rows.items():
        handles.append(pinned(stack, pid))
        require(identity(PROC / str(pid))[:2] == owner, "descendant replaced")
    watchdogs = [pid for pid in tree if (PROC / str(pid) / "exe").samefile(binary)]
    require(len(watchdogs) == 1 and os.getpgid(watchdogs[0]) == root
            and b"--plugin-watchdog" in (PROC / str(watchdogs[0]) / "cmdline").read_bytes().split(b"\0"),
            "missing Core watchdog")
    depth = len(inner(desktop_pid))
    nested = {pid: inner(pid) for pid in tree}
    # All three observations use the controller's PID namespace, including
    # descendants which have created further namespaces of their own.
    for role in ("browser", "supervisor"):
        expected = [row for row in blank["samples"][-1]["roles"] if row["role"] == role]
        if role == "supervisor" and blank["topology"] == "direct":
            require(not expected, "unexpected supervisor")
            continue
        require(len(expected) == 1, "no unique CEF entry")
        row = expected[0]
        match = [pid for pid, ids in nested.items() if len(ids) == depth + 1 and ids[depth] == row["pid"]]
        executable = "taomni_cef_qa" if role == "browser" else "taomni_cef_host_qa"
        require(len(match) == 1 and (PROC / str(match[0]) / "exe").samefile(runtime / executable)
                and identity(PROC / str(match[0]))[0] == row["start"], "foreign engine")
    require(descendants(root) == rows and not any(stopped(fd, 0) for fd in handles)
            and identity(PROC / str(root))[1] == desktop_pid
            and "libcef.so" not in (PROC / str(desktop_pid) / "maps").read_text(),
            "changed owner tree")
    return handles, {"tracked": len(handles), "watchdog": True, "boundToDesktop": True,
                     "cefInDesktop": False, "entryMatched": True}


def shutdown_fd(fd: int) -> None:
    signal.pidfd_send_signal(fd, signal.SIGKILL)
    require(stopped(fd, time.monotonic() + 8), "desktop did not stop")
