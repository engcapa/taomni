"""Attach the B1 comparison to a signed runner's live Unix child.

The caller owns the installed binary, entire process tree, independent platform
observer and final cleanup. No stand-alone launch or caller-supplied URL.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import select
import socket
import time
from typing import Protocol

from bridge import Exchange, SIZE, read_frame, require
from linux_graphics import Graphics, sample as graphics_sample

VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
PLATFORMS = {"linux-x86_64": "gl", "darwin-aarch64": "metal", "darwin-x86_64": "metal"}
REQUIRED = {"renderer", "network", "gpu"}
LAUNCHES = REQUIRED | {"storage", "zygote"}


@dataclass(frozen=True)
class Census:
    platform: str
    browser_pid: int
    runtime_digest: str
    angle: str
    # All entries must be classified by the independent OS observer.
    roles: frozenset[str]
    refusals: tuple[str, ...]
    hardware: bool
    offline: bool
    tree_complete: bool
    graphics: Graphics | None = None


class Owner(Protocol):
    browser_pid: int
    runtime_digest: str
    platform: str

    def observe(self) -> Census: ...


def check(owner: Owner, sample: Census, launches: set[str]):
    require(sample.platform == owner.platform and sample.platform in PLATFORMS
            and sample.browser_pid == owner.browser_pid > 1
            and sample.runtime_digest == owner.runtime_digest and len(sample.runtime_digest) == 64
            and sample.angle == PLATFORMS[sample.platform] and sample.hardware is True
            and sample.offline is True and sample.tree_complete is True and sample.refusals == ()
            and REQUIRED <= launches <= sample.roles and sample.roles <= LAUNCHES)
    require(("zygote" in sample.roles) == sample.platform.startswith("linux-"))
    if sample.platform == "linux-x86_64":
        require(isinstance(sample.graphics, Graphics) and sample.graphics.valid()
                and sample.graphics.pid != sample.browser_pid)


def observe(owner: Owner, child: socket.socket, root: Path, bridge: Exchange):
    require(child.family == socket.AF_UNIX and child.type == socket.SOCK_STREAM)
    child.settimeout(0.5)
    start = time.monotonic()
    ping = None
    ping_at = start
    stage = "bootstrap"
    launches = set()
    pongs = 0
    buffer = bytearray()

    def send(code, data=bytes(12)):
        child.sendall(code + data)

    previous = None

    def verify():
        nonlocal previous
        census = owner.observe()
        check(owner, census, launches)
        if owner.platform == "linux-x86_64":
            observed = graphics_sample(census.graphics.pid, census.graphics.start)
            require(observed.continues(census.graphics))
            require(previous is None or observed.continues(previous))
            previous = observed
        require(time.monotonic() - start < (25 if stage == "blank" else 180))

    while True:
        now = time.monotonic()
        require(now - start < (180 if stage in {"interactive", "closing", "closed"} else 25))
        if ping is not None:
            require(now - ping < 3)
        elif now >= ping_at and stage in {"blank", "interactive"}:
            ping = now
            send(b"H")
        if stage == "interactive" and not bridge.closed:
            bridge.poll(lambda data: send(b"W", data))
        if stage == "interactive" and bridge.closed and ping is None:
            verify()
            send(b"Q")
            stage = "closing"
        if not select.select([child], [], [], 0.005)[0]:
            continue
        chunk = child.recv(4096)
        require(chunk)
        buffer.extend(chunk)
        while b"\n" in buffer:
            raw, _, buffer = buffer.partition(b"\n")
            require(0 < len(raw) <= 128)
            line = raw.decode("ascii")
            if line == "bootstrap " + VERSION and stage == "bootstrap":
                stage = "starting"
            elif line.startswith("launch ") and stage in {"starting", "blank", "interactive"}:
                role = line[7:]
                require(role in LAUNCHES and (role not in {"gpu", "network"} or role not in launches))
                launches.add(role)
            elif line == "blank" and stage == "starting":
                require(read_frame(root) == b"\xff" * SIZE)
                stage = "blank"
            elif line == "heartbeat" and ping is not None:
                require(time.monotonic() - ping < 3)
                ping = None
                ping_at = time.monotonic() + 0.5
                verify()
                pongs += 1
                if pongs == 3 and stage == "blank":
                    send(b"F")
                    stage = "releasing"
            elif line == "released" and stage == "releasing":
                stage = "interactive"
                bridge.channel.send("ready")
            elif line.startswith(("view ", "state ", "isolated ")) and stage in {"interactive", "closing"}:
                bridge.event(line, root)
            elif line == "closed" and stage == "closing":
                stage = "closed"
            elif line == "shutdown" and stage == "closed":
                require(not buffer and bridge.metrics["acks"] > 0 and child.recv(1) == b"")
                return bridge.metrics
            else:
                raise ValueError("unexpected Unix surface event")
        require(len(buffer) <= 128)
