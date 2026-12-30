"""One-way, controller-only evidence from the current private Weston seat.

A new unnamed packet socket carries bounded facts, never a path, image or
descriptor. The sender lives outside the controller PID namespace. Kernel
credentials and clock readings are checked on every packet. This control
cannot itself authorize a document.
"""
from __future__ import annotations

import hashlib
import os
import socket
import time

from control_channels import CREDENTIALS, MAX_PACKET, read_packet


WHITE = hashlib.sha256(b"\xff" * (800 * 500 * 4)).hexdigest()
MAX_FRAMES = 256
# Diagnostic sampling at 100 ms. This is not a product performance budget.
MAX_AGE_NS = 500_000_000


def require(ok: bool):
    if not ok:
        raise ValueError("invalid-live-seat")


def pair():
    writer, reader = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    try:
        reader.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        reader.shutdown(socket.SHUT_WR)
        writer.shutdown(socket.SHUT_RD)
        writer.setblocking(False)
        return writer, reader
    except BaseException:
        writer.close()
        reader.close()
        raise


def packet(row: dict) -> str:
    """Do not expose an outer PID, seat contents or arbitrary strings."""
    output = row["output"]
    shape = ("roots", "main", "width", "height", "bufferWidth", "bufferHeight", "outputs")
    white = (tuple(row[k] for k in shape) == (1, 1, 800, 500, 800, 500, 1)
             and output["status"] == 0 and output["sha256"] == row["sha256"] == WHITE
             and row["difference"] == output["difference"])
    fields = [row[k] for k in ("seq", "monotonicNs", "local", "start", "object")]
    fields.extend(output[k] for k in ("window", "x", "y"))
    require(all(type(v) is int and 0 <= v < 2**64 for v in fields))
    payload = "WB1/" + "/".join(map(str, fields)) + ("/white" if white else "/refused")
    require(len(payload) <= MAX_PACKET)
    return payload


def read_queue(reader: socket.socket) -> list[str]:
    expected = CREDENTIALS.pack(0, os.getuid(), os.getgid())
    require(os.getuid() != 0 and reader.family == socket.AF_UNIX
            and reader.getsockopt(socket.SOL_SOCKET, socket.SO_TYPE) == socket.SOCK_SEQPACKET
            and reader.getsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED) == 1
            and reader.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, CREDENTIALS.size) == expected
            and reader.getsockname() == reader.getpeername() == "")
    packets = []
    while len(packets) <= MAX_FRAMES:
        try:
            packets.append(read_packet(reader, 0, 0))
        except BlockingIOError:
            return packets
    raise ValueError("excess-seat-frames")


def owner(report: dict) -> tuple[int, int]:
    require(len(report["samples"]) == 3)
    owners = []
    for sample in report["samples"]:
        rows = [r for r in sample["roles"] if r["role"] == "browser"]
        require(len(rows) == 1 and rows[0]["imageKnown"] is True and rows[0]["mappedExpectedCef"] is True)
        owners.append((rows[0]["pid"], rows[0]["start"]))
    require(len(set(owners)) == 1 and all(type(pid) is int and type(start) is int for pid, start in owners))
    pid, start = owners[0]
    require(pid > 1 and start > 0)
    return pid, start


def prove(packets: list[str], browser: tuple[int, int], opened: int, checked: int) -> dict:
    require(3 <= len(packets) <= MAX_FRAMES and 0 < opened < checked)
    previous = geometry = None
    fresh = 0
    for text in packets:
        values = text.split("/")
        require(len(values) == 10 and values[0] == "WB1" and values[-1] == "white"
                and all(v.isascii() and v.isdecimal() and len(v) <= 20
                        and str(int(v)) == v for v in values[1:-1]))
        seq, stamp, local, start, surface, window, x, y = map(int, values[1:-1])
        require(3 < seq <= 1850 and 0 < stamp <= checked and (local, start) == browser
                and 0 < surface < 2**32 and 0 < window < 2**32 and x <= 640 and y <= 400)
        current = (surface, window, x, y)
        if previous is not None:
            require(seq == previous[0] + 1 and previous[1] < stamp and geometry == current)
        if stamp > opened:
            fresh += 1
        previous = seq, stamp
        geometry = current
    require(fresh >= 3 and checked - previous[1] <= MAX_AGE_NS)
    material = "\n".join([f"WB1/{opened}/{checked}", *packets]).encode("ascii")
    return {"frames": len(packets), "fresh": fresh, "last": previous[0],
            "sha256": hashlib.sha256(material).hexdigest()}


def observe(report: dict, origin: int, reader: socket.socket) -> dict:
    """Drain once after the third heartbeat. Never extend the launch deadline."""
    try:
        packets = read_queue(reader)
        checked = time.monotonic_ns()
        opened = origin + round(report["timeline"][-1]["ms"] * 1_000_000)
        require(report["timeline"][-1]["event"] == "blank")
        proof = prove(packets, owner(report), opened, checked)
        return {"state": "observed", "originNs": origin, "checkedNs": checked, **proof}
    except (ValueError, OSError, KeyError, TypeError, IndexError, OverflowError):
        return {"state": "unverified"}
