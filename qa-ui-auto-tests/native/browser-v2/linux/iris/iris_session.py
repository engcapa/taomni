"""Linux Iris control channel and independently witnessed owner chain."""
from __future__ import annotations

import os
import re
import secrets
import select
import socket

import control_channels
import sandbox_observer as sandbox
from sandbox_observer import require


def topology_size(topology):
    require(topology in ("host", "direct"), "unexpected Iris entry")
    return 14 if topology == "host" else 13


class Session:
    def __init__(self, stream: socket.socket, peer: int, topology: str):
        topology_size(topology)
        self.stream = stream
        self.peer = peer
        self.received = self.sent = 0
        challenge = control_channels.read_packet(stream, peer, 8)
        match = re.fullmatch(f"QA3/iris/{topology}/([a-f0-9]{{32}})", challenge)
        mine = secrets.token_hex(16)
        require(match and match[1] != mine, "wrong Iris handshake")
        self.prefix = match[1] + mine + "/"
        self.write(f"QA3/owner/{topology}/{mine}")
        require(self.read(8) == "iris-ready", "missing Iris acknowledgement")
        if topology == "host":
            require(self.read(8) == "engine", "missing inner handshake")

    def write(self, value):
        data = value.encode("ascii")
        require(self.stream.send(data) == len(data), "incomplete Iris packet")

    def send(self, op):
        require(op in ("F", "H", "Q"), "invalid operation")
        self.sent += 1
        self.write(f"{self.prefix}{self.sent}/{op}")

    def read(self, timeout):
        packet = control_channels.read_packet(self.stream, self.peer, timeout)
        self.received += 1
        header = f"{self.prefix}{self.received}/"
        require(packet.startswith(header) and 0 < len(packet) - len(header) <= 80, "wrong Iris envelope")
        return packet[len(header):]

    def eof(self):
        try:
            self.read(2)
        except ValueError as error:
            if str(error) == "channel-closed":
                return
            raise
        raise ValueError("unexpected trailing packet")


def endpoints(topology, owner, entry, browser):
    topology_size(topology)
    require(all(type(pid) is int and pid > 1 for pid in (owner, entry, browser))
            and owner not in (entry, browser) and (entry != browser) == (topology == "host"),
            "incorrect controller chain")
    if topology == "host":
        return {entry: ("supervisor", owner, sandbox.HOST), browser: ("browser", entry, sandbox.CLIENT)}
    return {entry: ("browser", owner, sandbox.CLIENT)}


class Witness:
    """Keep both pidfds open from handshake through reaping. Never export nonces."""
    def __init__(self, stack, child, topology, channels, report):
        self.primary = channels.copy()
        self.channels = channels
        self.owner = os.getpid()
        self.entry = child.pid
        self.browser = child.pid
        self.topology = topology
        self.internal = {}
        if topology == "host":
            self.browser, = [pid for pid, item in sandbox.processes().items() if item[1] == self.entry]
            self.internal = self.second_pair()
            channels.update(self.internal)
        self.expected = endpoints(topology, self.owner, self.entry, self.browser)
        self.pins = {}
        self.watches = {}
        for pid in self.expected:
            fd = os.pidfd_open(pid)
            stack.callback(os.close, fd)
            self.watches[pid] = select.poll()
            self.watches[pid].register(fd, select.POLLIN)
            self.pins[pid] = sandbox.identity(sandbox.PROC / str(pid))[0]
        self.check()
        self.record = report["control"] = dict(topology=topology, owner=self.owner, entry=self.entry,
                                               browser=self.browser, pairs=len(channels) // 2,
                                               authenticated=True, exited=False)

    def second_pair(self):
        return control_channels.second_pair(sandbox.PROC / str(self.entry),
                                            sandbox.PROC / str(self.browser), self.primary)

    def check(self):
        for pid, (_, parent, expected) in self.expected.items():
            path = sandbox.PROC / str(pid)
            require(sandbox.identity(path)[:2] == (self.pins[pid], parent)
                    and os.path.samefile(path / "exe", expected) and not self.watches[pid].poll(0),
                    "changed channel owner")
        require(not self.internal or self.second_pair() == self.internal, "changed internal endpoints")

    def finish(self, child, wire):
        require(child.wait(timeout=5) == 0, "entry failed")
        wire.eof()
        for watch in self.watches.values():
            require(any(flags & select.POLLIN for _, flags in watch.poll(0)), "channel owner still running")
        self.record["exited"] = True


def verify(report, rows, *, exited=True):
    evidence = report["control"]
    topology = report["topology"]
    expected = endpoints(topology, evidence["owner"], evidence["entry"], evidence["browser"])
    require(evidence["topology"] == topology and evidence["authenticated"] is True and evidence["exited"] is exited
            and type(evidence["pairs"]) is int and evidence["pairs"] == len(expected)
            and evidence["owner"] not in {r["pid"] for r in rows}
            and {r["pid"]: (r["role"], r["parent"]) for r in rows
                 if r["role"] in ("supervisor", "browser")} ==
            {pid: info[:2] for pid, info in expected.items()}, "unverified controller chain")
    if topology == "host":
        require([r["pid"] for r in rows if r["parent"] == evidence["entry"]] == [evidence["browser"]],
                "unexpected supervisor child")
