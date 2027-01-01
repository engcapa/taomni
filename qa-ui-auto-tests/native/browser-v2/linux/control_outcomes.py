"""Bounded reports between the Linux loss observer and its own controller.

A rejected handshake or a controller exit cannot stand in for a loss test.
Only the independent observer, which knows the controller PID, accepts proof.
"""
from __future__ import annotations

import json
import socket
import subprocess

from control_channels import MAX_PACKET, ChannelReadTimeout, read_packet


STAGES = frozenset({
    "launch", "identity", "hello", "engine", "initialized", "blank", "heartbeat",
    "ready", "instruction", "stall", "close", "exit", "result",
})
# Reject arbitrary exception text, especially command content and local paths.
ERRORS = frozenset({
    "channel-closed", "empty-packet", "packet-oversize", "ancillary-truncated", "unexpected-handles",
    "credential-count", "wrong-peer", "packet-encoding", "control-deadline", "heartbeat-deadline",
    "missing-request-guard", "missing-engine-handshake", "wrong-ready-stage", "wrong-controller-instruction",
    "wrong-entry-owner", "entry-mismatch", "entry-changed", "incorrect-hello", "unexpected-command",
    "short-write", "stale-packet", "unsupported-command", "duplicate-challenge",
})
CATEGORIES = (
    (ChannelReadTimeout, "read-timeout"),
    (TimeoutError, "timeout"),
    (subprocess.TimeoutExpired, "process-timeout"),
    (BrokenPipeError, "broken-pipe"),
    (ConnectionResetError, "reset"),
    (OSError, "system"),
    (ValueError, "protocol"),
)


FAILURES = ERRORS | {"internal"} | {tag for _, tag in CATEGORIES}


def reason(error: BaseException) -> str:
    if type(error) is ValueError and str(error) in ERRORS:
        return str(error)
    return next((tag for kind, tag in CATEGORIES if isinstance(error, kind)), "internal")


def write(channel: socket.socket, message: list) -> None:
    packet = json.dumps(message, separators=(",", ":"), allow_nan=False).encode("ascii")
    if len(packet) > MAX_PACKET or channel.send(packet) != len(packet):
        raise ValueError("loss-report-size")


def refused(channel: socket.socket, stage: str, error: BaseException):
    try:
        channel.settimeout(1)
        write(channel, ["failed", stage, reason(error)])
    except (OSError, ValueError):
        # The observer still sees a hangup or timeout. Never turn this into
        # a second normal response or keep the controller alive on failure.
        pass


def receive(channel: socket.socket, peer: int) -> tuple:
    packet = read_packet(channel, peer, 30)
    try:
        value = json.loads(packet)
    except (ValueError, RecursionError):
        raise ValueError("loss-report-format") from None
    if isinstance(value, list):
        if (len(value) == 3 and value[0] == "failed" and isinstance(value[1], str)
                and value[1] in STAGES and isinstance(value[2], str)
                and value[2] in FAILURES):
            raise ValueError(f"controller-{value[1]}-{value[2]}")
        if len(value) == 2 and type(value[0]) is int and type(value[1]) in (list, dict):
            return value[0], value[1]
    raise ValueError("loss-report-format")
