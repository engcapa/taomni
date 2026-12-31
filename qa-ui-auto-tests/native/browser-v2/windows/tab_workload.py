"""Production channel workload, bounded to 20 in-process OSR surfaces."""
from __future__ import annotations

import hashlib
import json
import math
import struct
import time

from candidate import require

TABS = 20
ACTIONS = 200
AREA = 800 * 500


def tab_document(peer, index):
    # The first tab has a separate route probe. Other tabs are unique, solid
    # colors. A repeated or dropped input cannot match the next requested color.
    html = (f'<!doctype html><meta charset=utf-8><style>html{{background:rgb(26,{index},91)}}</style>'
            '<script>let n=0;function show(e){if(!e.isTrusted)return;'
            'if((n%2===0&&e.type==="click")||(n%2===1&&e.type==="keydown"&&e.keyCode===88)){'
            'document.documentElement.style.backgroundColor="rgb(50,"+(++n)+",60)"}}'
            'addEventListener("click",show);addEventListener("keydown",show);</script>').encode()
    peer.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n"
                 b"Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; "
                 b"script-src 'unsafe-inline'\r\nConnection: close\r\nContent-Length: "
                 + str(len(html)).encode() + b"\r\n\r\n" + html)


def tab_pixels(index):
    return bytes([91, index, 26, 255]) * AREA


def input_pixels(index):
    return bytes([60, index, 50, 255]) * AREA


def footprint(members):
    import psutil
    samples = [psutil.Process(item["pid"]).memory_info() for item in members]
    return {"processes": len(samples), "rssBytes": sum(m.rss for m in samples),
            "privateBytes": sum(m.private for m in samples)}


def verify_tabs(data):
    def valid(value):
        return type(value) in {float, int} and math.isfinite(value) and 0 < value < 25000

    require(sorted(data["closed"]) == list(range(2, TABS + 1)), "incomplete tab close callbacks")
    expected = [hashlib.sha256(tab_pixels(i)).hexdigest() for i in range(2, TABS + 1)]
    require(data["paints"] == expected and len(data["firstMs"]) == TABS - 1
            and all(map(valid, data["firstMs"])), "incomplete tab paints")
    require(set(data["memory"]) == {"1", "5", "20", "afterInput"}, "missing process samples")
    for point in data["memory"].values():
        require(set(point) == {"processes", "rssBytes", "privateBytes"}
                and all(type(v) is int and v > 0 for v in point.values()), "invalid process samples")
    require(len(data["inputMs"]) == ACTIONS and all(map(valid, data["inputMs"]))
            and data["lastPaint"] == hashlib.sha256(input_pixels(ACTIONS)).hexdigest(),
            "incomplete input samples")


class Workload:
    def __init__(self, record, send, census, stream):
        self.report = record["tabs"] = {"closed": [], "paints": [], "firstMs": [], "inputMs": [],
                                         "memory": {"1": footprint(record["fixture"])}}
        self.record = record
        self.send = send
        self.census = census
        self.stream = stream
        self.index = 1
        self.states = {}
        self.pending_ping = False
        self.ping_at = time.monotonic()
        self.done = False
        self.advance()

    def advance(self):
        self.index += 1
        self.states[self.index] = [self.stream(), 0, 0]
        self.started = time.monotonic()
        self.send(0, b"O" + struct.pack("<I", self.index))

    def command(self, surface, kind, **fields):
        state = self.states[surface]
        state[1] += 1
        viewport = 2 if fields.get("visible") is False or surface < self.index else 1
        self.send(surface, json.dumps(dict(kind=kind, sequence=state[1], viewport=viewport,
                                           **fields)).encode())

    def tick(self):
        now = time.monotonic()
        if self.pending_ping:
            require(now < self.ping_at + 3, "tab heartbeat overdue")
        elif not self.done and now >= self.ping_at + 2:
            self.pending_ping = True
            self.ping_at = now
            self.send(0, b"P")
        return self.done and not self.pending_ping

    def close(self, line):
        index = int(line.removeprefix("tab closed "))
        require(self.done and index in self.states and index not in self.report["closed"],
                "early or duplicate tab close")
        self.report["closed"].append(index)

    def message(self, surface, packet):
        if not surface:
            require(self.pending_ping and packet == b"P", "unexpected tab control packet")
            self.pending_ping = False
            return
        require(surface in self.states, "unknown tab")
        state = self.states[surface]
        if packet == b"open":
            require(surface == self.index and state[1] == 0, "wrong open receipt")
            self.command(surface, "visibility", width=800, height=500, visible=True)
            return
        require(state[1], "tab event before open")
        paint = state[0].frame(packet, max_view=2)
        if not paint:
            return
        frame, pixels = paint
        require(frame == state[2] + 1, "missing tab paint")
        state[2] = frame
        if self.done:
            return
        self.command(surface, "ack", frame=frame)
        if surface != self.index:
            return
        duration = round(1000 * (time.monotonic() - self.started), 3)
        if len(self.report["paints"]) < surface - 1:
            if pixels != tab_pixels(surface):
                return
            self.report["paints"].append(hashlib.sha256(pixels).hexdigest())
            self.report["firstMs"].append(duration)
            if surface in (5, TABS):
                name = "tabs" + str(surface)
                self.census(name)
                self.report["memory"][str(surface)] = footprint(self.record[name])
            if surface < TABS:
                self.command(surface, "visibility", visible=False)
                self.advance()
                return
            self.command(surface, "focus", focused=True)
        else:
            if pixels != input_pixels(len(self.report["inputMs"]) + 1):
                return
            self.report["inputMs"].append(duration)
            if len(self.report["inputMs"]) == ACTIONS:
                self.report["lastPaint"] = hashlib.sha256(pixels).hexdigest()
                self.done = True
                return
        self.started = time.monotonic()
        for down in (True, False):
            if len(self.report["inputMs"]) % 2:
                self.command(surface, "key", down=down, keyCode=88, modifiers=0)
            else:
                self.command(surface, "pointer", action="down" if down else "up", x=75, y=64, button=0)
