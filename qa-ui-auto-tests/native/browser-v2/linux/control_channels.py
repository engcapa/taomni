"""Account for every end of the private Linux QA control connections."""
from __future__ import annotations

from itertools import islice
import os
from pathlib import Path
import re
import socket


MAX_HANDLES = 4096
SOCKET = re.compile(r"socket:\[([1-9][0-9]*)\]")
PRIMARY = {"controller", "entry"}
INTERNAL = {"host", "client"}


def pair(controller: socket.socket, entry: socket.socket) -> dict[str, str]:
    ends = {}
    for label, endpoint in (("controller", controller), ("entry", entry)):
        name = os.readlink(f"/proc/self/fd/{endpoint.fileno()}")
        if not SOCKET.fullmatch(name) or name in ends:
            raise ValueError("invalid-control-pair")
        ends[name] = label
    return ends


def descriptors(entry: Path):
    with os.scandir(entry / "fd") as directory:
        names = [item.name for item in islice(directory, MAX_HANDLES + 1)]
    if not 1 <= len(names) <= MAX_HANDLES or not all(item.isdecimal() for item in names):
        raise ValueError("invalid-descriptor-count")
    for name in names:
        yield name, os.readlink(entry / "fd" / name)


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
