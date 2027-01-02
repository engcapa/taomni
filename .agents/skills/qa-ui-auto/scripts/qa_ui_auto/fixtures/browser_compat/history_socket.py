"""Witness no-cache history and two independent tab lifetimes over real WebSockets."""
from __future__ import annotations

from pathlib import Path
import time

from .monitor import until
from .package import check
from .route_socket import NavigationSocket


STREAMS = ("journal-stream", "map-stream")
SCRIPT = Path(__file__).with_suffix(".js")


def instrument(key, edition, html):
    # Monitor only the original history entry. A network traversal is a new
    # document and must never recreate the original session. Each explicitly
    # opened map, on the other hand, has its own independent session.
    if key == "map" or (key == "journal" and edition == 1):
        script = SCRIPT.read_text(encoding="utf-8").replace("$EDITION", str(edition))
        return html.replace("</script>", script + "\n</script>")
    return html


class HistorySockets:
    def __init__(self, lab):
        self.lab = lab
        self.entries = {}
        lab.paths.add("journal-stream")
        lab.extensions.update({key: self.serve for key in STREAMS})

    async def serve(self, request, route):
        from aiohttp import web

        lab = self.lab
        endpoint = request.match_info["task"]
        key = endpoint.removesuffix("-stream")
        edition = lab.count(key)
        check(endpoint in STREAMS and route == "direct" and request.method == "GET" and not request.query
              and request.headers.get("Origin") == lab.access.origin(secure=False),
              "Unexpected history WebSocket origin, route or request")
        expected = [("journal", 1), ("map", 1), ("map", 2)]
        check(len(self.entries) < len(expected) and expected[len(self.entries)] == (key, edition)
              and lab.count(endpoint) == edition and not lab.channels
              and all(item.finished and item.ws.closed for item in self.entries.values()),
              "An unexpected history WebSocket opened or overlapped its predecessor")
        observer = self.entries[key, edition] = NavigationSocket()
        ws = web.WebSocketResponse(max_msg_size=256)
        await ws.prepare(request)
        lab.channels.add(ws)
        try:
            await observer.exchange(ws, request.transport, route, f"{lab.token}-{key}-{edition}")
        finally:
            lab.channels.discard(ws)
        return ws

    def opened(self, key, edition, page):
        item = self.entries[key, edition]
        check(item.page is None and item.hidden == "not-observed", "A stale WebSocket was reused")
        self.lab.perform(item.opened(self.lab, page))
        return self.live(item)

    def live(self, item):
        proof = self.lab.perform(item.snapshot(self.lab))
        check(proof["original"] and proof["channels"] == 1 and proof["pagehide"] == "not-observed"
              and not any(proof[k] for k in ("closed", "readerDone", "transportClosing")),
              "The live tab lost its original WebSocket")
        return proof

    def departure(self, item, *, allow_cache=False):
        lab = self.lab
        before = time.monotonic()

        def inspect():
            lab.healthy()
            proof = lab.perform(item.snapshot(lab))
            if proof["closed"] and proof["readerDone"] and not proof["original"] and not proof["channels"]:
                return proof
            # Chrome can freeze delivery of the disconnection task until Back.
            # Only a trusted persisted pagehide on this exact WS can defer it.
            if (allow_cache and proof["pagehide"] == "persisted" and proof["original"]
                    and proof["channels"] == 1 and not proof["closed"] and not proof["readerDone"]
                    and not proof["transportClosing"]):
                return proof

        try:
            return until(inspect, "Previous document's WebSocket failed to retire", 8)
        finally:
            proof = lab.perform(item.snapshot(lab))
            lab.case.record("history-socket", dict(proof, allowCache=allow_cache,
                                                   waitedMs=round((time.monotonic()-before)*1000)))

    def history(self, phase, page):
        lab = self.lab
        item = self.entries["journal", 1]
        check(page["mount"] == item.page["mount"] and page["document"] > item.page["document"],
              "History navigation did not replace the visible document in the same surface")
        proof = self.departure(item, allow_cache=phase == "second")
        if phase == "returned":
            cached = lab.seen("journal", "same")
            if cached:
                lab.wait("journal-stream", "same", seconds=8)
            check(cached == lab.seen("journal-stream", "same") == int(proof["pagehide"] == "persisted"
                  and lab.count("journal") == 1) and lab.count("journal") == 2-cached,
                  "History returned without a matching original document or a fresh GET")
            proof["restoredOriginal"] = bool(cached)
        return proof

    def tab(self, phase, page):
        edition = self.lab.count("map")
        if phase in ("third", "reopened"):
            return self.opened("map", edition, page)
        item = self.entries["map", edition]
        if phase in ("switched", "selected"):
            check((page["mount"] == item.page["mount"]) == (phase == "selected"),
                  "An unrelated surface replaced the original map")
            return self.live(item)
        return self.departure(item)

    def drained(self):
        check(len(self.entries) == 3 and not self.lab.channels
              and all(item.page and item.finished and item.ws.closed for item in self.entries.values()),
              "The tab sockets must retire before the last page or the test lab closes")


def audit(lab, expected):
    for key, count in (("journal", min(1, expected["journal"])), ("map", expected["map"])):
        endpoint = key + "-stream"
        check(lab.count(endpoint) == lab.count(endpoint, "direct") == lab.seen(key, "socket") == count
              and not lab.seen(key, "failed"), "Unexpected, missing or duplicate WebSocket handshake")
    check(not lab.seen("journal-stream", "failed"), "The original history document was lost")
