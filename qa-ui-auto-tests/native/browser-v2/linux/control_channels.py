"""Account for every end of the private Linux QA control connections."""
from __future__ import annotations

import array
from itertools import islice
import os
from pathlib import Path
import re
import select
import socket
import struct


MAX_HANDLES = 4096
SOCKET = re.compile(r"socket:\[([1-9][0-9]*)\]")
PRIMARY = {"controller", "entry"}
INTERNAL = {"host", "client"}


CREDENTIALS = struct.Struct("3i")
MAX_PACKET = 160


class ChannelReadTimeout(TimeoutError):
    """Startup polls may expire before a full read deadline."""


def discard_handles(records: list) -> bool:
    # MSG_CMSG_CLOEXEC does not release descriptors already installed by
    # recvmsg. Drop all complete integers, including on ancillary truncation.
    found = False
    for level, kind, payload in records:
        if (level, kind) != (socket.SOL_SOCKET, socket.SCM_RIGHTS):
            continue
        found = True
        handles = array.array("i")
        handles.frombytes(payload[:len(payload) - len(payload) % handles.itemsize])
        for descriptor in handles:
            os.close(descriptor)
    return found


def read_packet(endpoint: socket.socket, peer: int, timeout: float) -> str:
    endpoint.settimeout(timeout)
    try:
        packet, records, flags, _ = endpoint.recvmsg(
            MAX_PACKET, socket.CMSG_SPACE(CREDENTIALS.size), socket.MSG_CMSG_CLOEXEC)
    except TimeoutError:
        raise ChannelReadTimeout from None
    if discard_handles(records):
        raise ValueError("unexpected-handles")
    if flags & socket.MSG_CTRUNC:
        raise ValueError("ancillary-truncated")
    if flags & socket.MSG_TRUNC:
        raise ValueError("packet-oversize")
    if not packet and not records:
        closed = select.POLLHUP | select.POLLRDHUP
        watch = select.poll()
        watch.register(endpoint, closed)
        if any(events & closed for _, events in watch.poll(0)):
            raise ValueError("channel-closed")
    if len(records) != 1:
        raise ValueError("credential-count")
    level, kind, value = records[0]
    if ((level, kind) != (socket.SOL_SOCKET, socket.SCM_CREDENTIALS)
            or len(value) != CREDENTIALS.size
            or CREDENTIALS.unpack(value) != (peer, os.getuid(), os.getgid())):
        raise ValueError("wrong-peer")
    if not packet:
        raise ValueError("empty-packet")
    if not packet.isascii():
        raise ValueError("packet-encoding")
    return packet.decode("ascii")


def pair(controller: socket.socket, entry: socket.socket) -> dict[str, str]:
    ends = {}
    for label, endpoint in (("controller", controller), ("entry", entry)):
        name = os.readlink(f"/proc/self/fd/{endpoint.fileno()}")
        if not SOCKET.fullmatch(name) or name in ends:
            raise ValueError("invalid-control-pair")
        ends[name] = label
    return ends


def descriptors(entry: Path):
    # Hold this process's exact fd directory and issue readlinkat while
    # walking it. Do not collect names and resolve them later via a PID.
    # Any disappeared descriptor still aborts the entire observation.
    root = os.open(entry / "fd", os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC | os.O_NOFOLLOW)
    try:
        handles = []
        with os.scandir(root) as directory:
            for item in islice(directory, MAX_HANDLES + 1):
                if not item.name.isdecimal() or len(handles) == MAX_HANDLES:
                    raise ValueError("invalid-descriptor-count")
                handles.append((item.name, os.readlink(item.name, dir_fd=root)))
        if not handles:
            raise ValueError("invalid-descriptor-count")
    finally:
        os.close(root)
    yield from handles


def second_pair(host: Path, client: Path, primary: dict[str, str]) -> dict[str, str]:
    """Resolve both *new* endpoints after the host has authenticated its child."""
    if len(primary) != 2 or set(primary.values()) != PRIMARY:
        raise ValueError("missing-primary")
    sockets = [link for _, link in descriptors(host) if SOCKET.fullmatch(link)]
    names = (client / "environ").read_bytes().split(b"\0")
    known = [v.split(b"=", 1)[1] for v in names if v.startswith(b"TAOMNI_CEF_QA_CHANNEL=")]
    if len(known) != 1 or not known[0].isdigit() or not 3 <= int(known[0]) < MAX_HANDLES:
        raise ValueError("second-channel-handle")
    # The entry gets the child side of the primary pair. The other endpoint
    # belongs exclusively to the controller. A duplicate is not a second pair.
    if len(sockets) != 2 or sorted(primary.get(link, "") for link in sockets) != ["", "entry"]:
        raise ValueError("second-channel-host")
    internal = next(link for link in sockets if link not in primary)
    peer = os.readlink(client / "fd" / str(int(known[0])))
    if not SOCKET.fullmatch(peer) or peer in primary or peer == internal:
        raise ValueError("second-channel-client")
    return {internal: "host", peer: "client"}


def close_on_exec(entry: Path, name: str, target: str) -> bool:
    fields = {}
    for line in (entry / "fdinfo" / name).read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("flags", "ino"):
            if key in fields:
                raise ValueError("duplicate-descriptor-field")
            fields[key] = value.strip()
    match = SOCKET.fullmatch(target)
    if (not match or fields.get("ino") != match[1]
            or os.readlink(entry / "fd" / name) != target):
        raise ValueError("changed-descriptor")
    return bool(int(fields["flags"], 8) & os.O_CLOEXEC)


def collect(entry: Path, channels: dict[str, str]) -> dict:
    """Do not collapse descriptors pointing to the same endpoint."""
    ends = []
    safe = True
    count = 0
    for name, target in descriptors(entry):
        count += 1
        if target in channels:
            ends.append(channels[target])
            if not close_on_exec(entry, name, target):
                safe = False
    return dict(fdCount=count, channelEnds=sorted(ends), channelsCloseOnExec=safe,
                inheritedControl=bool(PRIMARY.intersection(ends)),
                inheritedInternal=bool(INTERNAL.intersection(ends)))


def consistent(row: dict, topology: str) -> bool:
    expected = []
    if topology == "host" and row["role"] == "supervisor":
        expected = ["entry", "host"]
    elif row["role"] == "browser":
        expected = ["client"] if topology == "host" else ["entry"]
    return (row.get("channelEnds") == expected and row.get("channelsCloseOnExec") is True
            and row.get("inheritedControl") is bool(PRIMARY.intersection(expected))
            and row.get("inheritedInternal") is bool(INTERNAL.intersection(expected))
            and type(row.get("fdCount")) is int and max(1, len(expected)) <= row["fdCount"] <= MAX_HANDLES)
