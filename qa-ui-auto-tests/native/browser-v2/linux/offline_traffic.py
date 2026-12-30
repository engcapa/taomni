"""Read only interface totals in the isolated QA run, never addresses or payloads."""
from __future__ import annotations

from pathlib import Path
import re
import socket


SELF = Path("/proc/self")
FIELDS = ("rxBytes", "rxPackets", "txBytes", "txPackets", "other")
LIMIT = 4096
COUNTER = re.compile(rb"(?:0|[1-9][0-9]{0,19})")
HEADER = (b"Inter-| Receive | Transmit",
          b"face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed")


def parse(raw: bytes) -> dict | None:
    """A fresh namespace must have just the loopback device with a full set of counters."""
    if len(raw) > LIMIT or not raw.endswith(b"\n"):
        return None
    lines = raw.splitlines()
    if len(lines) != 3 or tuple(b" ".join(line.split()) for line in lines[:2]) != HEADER:
        return None
    name, _, data = lines[2].partition(b":")
    values = data.split()
    if name.strip() != b"lo" or len(values) != 16 or any(not COUNTER.fullmatch(v) for v in values):
        return None
    totals = [int(v) for v in values]
    if any(v >= 2**64 for v in totals):
        return None
    return dict(rxBytes=totals[0], rxPackets=totals[1], txBytes=totals[8], txPackets=totals[9],
                other=sum(totals[2:8] + totals[10:]))


def sample(process: Path = SELF) -> dict | None:
    try:
        with (process / "net/dev").open("rb") as stream:
            return parse(stream.read(LIMIT + 1))
    except OSError:
        return None


def silent(data) -> bool:
    return (isinstance(data, dict) and set(data) == set(FIELDS)
            and all(type(value) is int and value == 0 for value in data.values()))


def calibrated(counters) -> bool:
    return (isinstance(counters, dict) and set(counters) == set(FIELDS)
            and all(type(value) is int for value in counters.values())
            and counters["rxPackets"] == counters["txPackets"] == 1
            and 0 < counters["rxBytes"] == counters["txBytes"] <= 65535
            and counters["other"] == 0)


def check_harness() -> dict:
    """Positive observation in a disposable namespace with no engine mounted.

    The signed browser runs in another network namespace. Do not mix a
    calibration packet into its zero-traffic record.
    """
    if (Path("/opt/taomni-cef-qa").exists() or Path("/workspace").exists()
            or Path("/proc/1/exe").readlink().name != "bwrap" or not silent(sample())):
        raise ValueError("invalid-traffic-control")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as receiver, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
        receiver.bind(("127.0.0.1", 0))
        receiver.settimeout(1)
        if sender.sendto(b"t", receiver.getsockname()) != 1 or receiver.recv(2) != b"t":
            raise ValueError("missing-local-transfer")
    counters = sample()
    if not calibrated(counters) or silent(counters):
        raise ValueError("missing-traffic-observation")
    print("Verified loopback traffic visibility in the separate inert control", flush=True)
    return counters
