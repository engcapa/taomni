"""Command and IDLE boundaries for the loopback IMAP peer."""
from __future__ import annotations

import select
from typing import BinaryIO, TYPE_CHECKING

if TYPE_CHECKING:
    import threading
    from .mail_fake_server import _ImapHandler


def command_line(stream: BinaryIO) -> bytes:
    """A Windows WebView teardown can reset an otherwise idle connection.

    Only a read between complete commands has EOF semantics. Preserve all
    delivery, literal, protocol, timeout and other transport failures.
    """
    try:
        return stream.readline()
    except ConnectionResetError:
        return b""


def idle(peer: _ImapHandler, waiter: threading.Event, tag: str) -> bool:
    # A timed-out socket makefile refuses subsequent reads. Poll readiness
    # instead, so a later DONE still completes the outstanding IDLE.
    state = peer.server.state
    try:
        peer.send("+ idling\r\n")
        while True:
            if waiter.is_set():
                waiter.clear()
                with state.lock:
                    count = len(state.folders["INBOX"].messages)
                peer.send(f"* {count} EXISTS\r\n")
            readable, _, _ = select.select([peer.connection], [], [], 0.2)
            if not readable:
                continue
            line = command_line(peer.rfile)
            if not line:
                return False
            if line.strip().upper() == b"DONE":
                break
    finally:
        with state.lock:
            if waiter in state.idle_waiters:
                state.idle_waiters.remove(waiter)
    peer.send(f"{tag} OK idle done\r\n")
    return True
