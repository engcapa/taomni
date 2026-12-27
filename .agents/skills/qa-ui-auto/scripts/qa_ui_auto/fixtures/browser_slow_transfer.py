"""Chunked fixture delivery with an optional, bounded publication race."""
from __future__ import annotations

import select
import socket
import threading
import time
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .browser_http import BrowserServers, _Handler


class DownloadBarrier:
    def __init__(self):
        self.held = threading.Event()
        self.released = threading.Event()
        self.aborted = threading.Event()

    def hold(self, servers: BrowserServers, sent: int) -> bool:
        servers.record("download-held", bytes_sent=sent)
        self.held.set()
        deadline = time.monotonic() + 70
        while not self.released.wait(.1):
            if servers.stopping.is_set() or time.monotonic() >= deadline:
                self.aborted.set()
                return False
        return not servers.stopping.is_set()


def send_body(handler: _Handler, payload: bytes, query: dict,
              barrier: DownloadBarrier | None) -> tuple[int, int, bool]:
    chunks = max(1, int(query.get("chunks", ["20"])[0]))
    delay_ms = max(0, int(query.get("delay_ms", ["80"])[0]))
    size = max(1, -(-len(payload) // chunks))
    sent, index, cancelled = 0, 0, False
    with handler.owner.lock:
        handler.owner.connections.add(handler.connection)
    try:
        for offset in range(0, len(payload), size):
            if handler.owner.stopping.is_set():
                break
            if barrier and offset >= len(payload) // 2 and not barrier.released.is_set():
                if not barrier.hold(handler.owner, sent):
                    cancelled = True
                    break
            piece = payload[offset:offset + size]
            handler.wfile.write(piece)
            handler.wfile.flush()
            sent += len(piece)
            index += 1
            if select.select([handler.connection], [], [], 0)[0]:
                try:
                    if not handler.connection.recv(1, socket.MSG_PEEK):
                        cancelled = True
                        break
                except OSError:
                    cancelled = True
                    break
            if delay_ms:
                time.sleep(delay_ms / 1000.0)
    except OSError:
        cancelled = True
    finally:
        with handler.owner.lock:
            handler.owner.connections.discard(handler.connection)
    return sent, index, cancelled
