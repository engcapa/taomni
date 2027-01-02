"""Observe the original 002 direct WebSocket until the first same-tab navigation."""
from __future__ import annotations

import time

from .monitor import until
from .package import check


class NavigationSocket:
    def __init__(self):
        self.ws = self.transport = self.page = None
        self.answered = self.finished = False
        self.hidden = "not-observed"

    async def exchange(self, ws, transport, route, token):
        check(self.ws is None and route == "direct" and transport is not None,
              "Unexpected initial route WebSocket")
        self.ws, self.transport = ws, transport
        try:
            async for message in ws:
                if not self.answered:
                    check(message.data == "open-" + token, "Unexpected websocket payload")
                    await ws.send_str("answer-" + token)
                    self.answered = True
                    continue
                # Pagehide is a measurement on the original connection.
                # Do not send a close, ping or reset from either observer.
                choices = {"cached-" + token: "persisted", "leaving-" + token: "not-persisted"}
                check(self.page and self.hidden == "not-observed" and message.data in choices,
                      "Unexpected or repeated navigation marker")
                self.hidden = choices[message.data]
        finally:
            self.finished = True

    async def opened(self, lab, page):
        check(self.answered and not self.finished and not self.ws.closed
              and lab.channels == {self.ws} and not self.transport.is_closing(),
              "Missing the direct page's live WebSocket")
        self.page = page

    async def snapshot(self, lab):
        code = self.ws.close_code
        return dict(pagehide=self.hidden, channels=len(lab.channels), original=self.ws in lab.channels,
                    closed=self.ws.closed, readerDone=self.finished,
                    transportClosing=self.transport.is_closing(),
                    closeCode={None: "none", 1000: "normal", 1001: "going-away",
                               1006: "interrupted"}.get(code, "other"))

    def departed(self, case, page):
        lab = case.lab
        check(self.page and self.page["mount"] == page["mount"]
              and page["document"] > self.page["document"],
              "IPv4 navigation did not replace the document in the same tab")
        start = time.monotonic()
        try:
            until(lambda: not lab.channels, "The old document's WebSocket did not close", 8)
        finally:
            proof = lab.perform(self.snapshot(lab))
            case.record("direct-navigation-socket", dict(proof, waitedMs=round((time.monotonic()-start)*1000)))
        check(proof["channels"] == 0 and not proof["original"] and proof["readerDone"] and proof["closed"]
              and lab.count("socket") == 1, "Old WebSocket survived or reconnected during navigation")
