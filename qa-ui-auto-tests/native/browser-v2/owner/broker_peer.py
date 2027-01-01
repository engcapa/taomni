"""Linux x86_64 fixed-tree QA only. Corroborate Chromium's one-way broker sockets.

Inspect kernel metadata only, before and after checking the original live
pair. No reads, writes, socket options changes, or exported identifiers.
Sharing a namespace with the service still precludes ordinary admission.
"""
from __future__ import annotations

from contextlib import ExitStack
import ctypes
import os
import platform
import select
import socket
import stat

import broker_scope
import control_channels
import service_view
from sandbox_observer import PROC, require
from zygote_scope import GET_PARENT, GET_USERNS, PID, USER, Names, owned, same


def endpoint(channel: socket.socket, creator: int, *, writer: bool) -> bytes:
    level = socket.SOL_SOCKET
    credentials = control_channels.CREDENTIALS
    require(not channel.get_inheritable() and channel.family == socket.AF_UNIX
            and channel.type == socket.SOCK_SEQPACKET and not channel.getsockname()
            and not channel.getpeername() and not channel.getsockopt(level, socket.SO_ACCEPTCONN)
            and os.getuid() != 0 and os.getgid() != 0
            and credentials.unpack(channel.getsockopt(level, socket.SO_PEERCRED, credentials.size))
            == (creator, os.getuid(), os.getgid()), "unexpected socket origin")
    poll = select.poll()
    poll.register(channel, select.POLLRDHUP)
    expected = [(channel.fileno(), select.POLLRDHUP)] if writer else []
    require(poll.poll(0) == expected, "wrong broker direction")
    cookie = channel.getsockopt(level, 57, 8)  # SO_COOKIE on Linux x86-64
    require(len(cookie) == 8 and any(cookie), "missing socket identity")
    return cookie


def inspect_end(row: dict, link: str, creator: int, writer: bool) -> bytes:
    require(platform.machine() == "x86_64" and platform.system() == "Linux", "unsupported ABI")
    entry = PROC / str(row["pid"])
    with ExitStack() as stack:
        handle = os.pidfd_open(row["pid"])
        stack.callback(os.close, handle)
        number, = [int(n) for n, target in control_channels.descriptors(entry) if target == link]
        # pidfd_getfd has no wrapper on this Python. Only the exact connected
        # socket from the service's two-entry private socket inventory qualifies.
        libc = ctypes.CDLL(None, use_errno=True)
        fd = libc.syscall(438, handle, number, 0)
        require(fd >= 0, "broker metadata unavailable")
        try:
            current = os.fstat(fd)
            require(stat.S_ISSOCK(current.st_mode) and link == f"socket:[{current.st_ino}]"
                    and os.path.samestat((entry / "fd" / str(number)).stat(), current),
                    "replaced broker descriptor")
            channel = socket.socket(fileno=fd)
        except BaseException:
            os.close(fd)
            raise
        with channel:
            value = endpoint(channel, creator, writer=writer)
            require(os.path.samestat((entry / "fd" / str(number)).stat(), current),
                    "changed broker descriptor")
            return value


def owners(guard: dict, service: dict, child: dict, *, local_proc=False) -> None:
    """Prove the waiter's and the service's distinct namespace ownership chains."""
    with ExitStack() as stack:
        names = Names(stack)
        outer = names.read("self")
        wait, inner, helper = [names.read(row["pid"]) for row in (guard, service, child)]
        require(same(outer["pid"], wait["pid"])
                and same(names.related(wait["user"], GET_PARENT, USER), outer["user"])
                and same(names.related(wait["net"], GET_USERNS, USER), wait["user"])
                and same(names.related(inner["user"], GET_PARENT, USER), wait["user"])
                and same(names.related(inner["pid"], GET_PARENT, PID), outer["pid"])
                and same(names.related(inner["pid"], GET_USERNS, USER), inner["user"] if local_proc else wait["user"])
                and same(names.related(inner["net"], GET_USERNS, USER), inner["user"])
                and owned(wait["user"]) and owned(inner["user"])
                and all(same(inner[k], helper[k]) for k in inner), "unverified namespace owner")


def observe(rows: list[dict], role: str, browser: int, floor: int, *, hardware=False) -> tuple:
    guard, inner = service_view.chain(rows, role, browser, floor, hardware=hardware)
    service, child = broker_scope.pair(rows, role, browser, floor, guarded=True, hardware=hardware)
    require(service is inner and all(r["filters"] >= floor + 2 for r in (service, child)),
            "missing independent service filter")
    service_view.clean(child, floor)
    service_view.live(guard, service, early=role == "gpu-process", hardware=hardware)
    snapshot = broker_scope.measure(service, child)
    owners(guard, service, child, local_proc=hardware)
    cookies = tuple(inspect_end(row, link, service["pid"], row is service)
                    for row, link in zip((service, child), snapshot[-1], strict=True))
    require(cookies[0] != cookies[1] and snapshot == broker_scope.measure(service, child),
            "unstable broker endpoints")
    service_view.live(guard, service, early=role == "gpu-process", hardware=hardware)
    return service_view.identity((guard, service, child)), snapshot, cookies


class Session:
    def __init__(self):
        self.initial = {}

    def check(self, sample: dict, browser: int, floor: int, *, hardware=False) -> None:
        rows = sample["roles"]
        require(not sample["gaps"] and sample["processCount"] == len(rows)
                and len({r["pid"] for r in rows}) == len(rows)
                and "process-churn" not in sample["blockers"], "incomplete broker census")
        confirmed = []
        for role in broker_scope.SERVICES:
            current = observe(rows, role, browser, floor, hardware=hardware)
            require(self.initial.setdefault(role, current) == current, "replaced service or broker")
            confirmed.extend(current[0])
        unknown = {r["pid"] for r in rows if r["role"] == "unknown"}
        require(len({item[0] for item in confirmed}) == 6
                and unknown <= {item[0] for item in confirmed}, "unaccounted child")
