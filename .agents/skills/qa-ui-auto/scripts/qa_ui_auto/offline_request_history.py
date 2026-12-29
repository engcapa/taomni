"""Direct browser-mode traffic evidence for the Core offline settings case.

The old website stub has no role in this document. Observe the isolated
Playwright context across reloads and independently check the real listener.
"""
from __future__ import annotations

import json
from pathlib import Path
import re
from urllib.parse import urlsplit

from .browser_request_history import identity
from .steps import StepError


CASE = "TC-BV2-008"
_PREFIX = "/bv2-policy-"
_PATHS = {_PREFIX + name for name in ("image", "style", "script")}
_HEAD = """async url => {
  const result = await fetch(url, {
    method: "HEAD", mode: "no-cors", credentials: "omit",
    referrerPolicy: "no-referrer", cache: "no-store",
    signal: AbortSignal.timeout(5000)
  });
  return result.type === "opaque";
}"""


class PolicyTraffic:
    def __init__(self, ctx):
        servers = ctx.browser_site_servers
        self.context = identity(ctx.page.context)
        self.servers = servers
        self.origin = servers.origin
        self.directory = Path(ctx.case_dir).resolve()
        self.path = self.directory / "browser-site.jsonl"
        if (ctx.case_id != CASE or ctx.cfg["app"]["mode"] != "browser"
                or not re.fullmatch(r"http://127\.0\.0\.1:[1-9]\d{0,4}", self.origin)
                or not re.fullmatch(r"[0-9a-f]{32}", servers.nonce)
                or servers.log.absolute() != self.path or self.path.resolve() != self.path
                or self.path.is_symlink() or self.path.read_bytes()):
            raise StepError("Expected the empty case-owned Browser policy listener")
        self.controls = 0
        self.control_path = None
        self.observed = 0
        self.unexpected = False
        self.listening = False
        self.listener = self.capture

    def capture(self, request) -> None:
        # Never record arbitrary addresses, query parameters or headers.
        try:
            url = request.url
            if self.control_path and url == self.origin + self.control_path and request.method == "HEAD":
                self.observed += 1
            elif (url.startswith(self.origin + "/") or _PREFIX in url
                  or urlsplit(url).path in _PATHS):
                self.unexpected = True
        except (ValueError, AttributeError, TypeError):
            self.unexpected = True

    def start(self, ctx) -> None:
        if self.listening:
            raise StepError("An offline listener is already active")
        self.context.on("request", self.listener)
        self.listening = True
        self.control(ctx)

    def close(self) -> None:
        if self.listening:
            self.listening = False
            self.context.remove_listener("request", self.listener)

    def control(self, ctx) -> None:
        self.check(ctx)
        self.control_path = self.marker(self.controls)
        try:
            if ctx.page.evaluate(_HEAD, self.origin + self.control_path) is not True:
                raise StepError("Missing browser-mode policy control response")
        finally:
            self.control_path = None
        self.controls += 1
        # The HTTP thread appends completion after sending the headers.
        # A client can finish HEAD a little earlier than that append.
        for _ in range(20):
            with self.servers.lock:
                count = len(self.path.read_text("utf-8").splitlines())
            if count >= self.controls * 2:
                break
            ctx.page.wait_for_timeout(25)
        self.check(ctx)

    def marker(self, n: int) -> str:
        return f"/bv2-observer-{self.servers.nonce}-{n}"

    def check(self, ctx) -> None:
        if (not self.listening or identity(ctx.page.context) is not self.context
                or ctx.case_id != CASE or ctx.browser_site_servers is not self.servers
                or self.directory != Path(ctx.case_dir).resolve()
                or self.servers.log.absolute() != self.path or self.servers.origin != self.origin
                or self.path.resolve() != self.path or self.path.is_symlink()
                or not self.path.is_file() or self.path.stat().st_size > 65536):
            raise StepError("The offline policy observation lost its original owner")
        if self.unexpected or self.observed != self.controls:
            raise StepError("Browser requested a blocked resource or missed a positive control")
        with self.servers.lock:
            events = [json.loads(line) for line in self.path.read_text("utf-8").splitlines()]
        if len(events) != 2 * self.controls:
            raise StepError("Unexpected traffic or incomplete listener evidence")
        for i in range(self.controls):
            request, response = events[i * 2:i * 2 + 2]
            if (not all(isinstance(row, dict) and row.get("method") == "HEAD" and row.get("status") == 200
                        and row.get("server") == "origin" and row.get("via") == "direct"
                        and row.get("path") == self.marker(i) for row in (request, response))
                    or request.get("event") != "request" or request.get("seq") != i + 1
                    or request.get("query") != "" or response.get("event") != "response"
                    or response.get("cancelled") is not False):
                raise StepError("The offline listener positive control no longer matches")


def setup(ctx) -> None:
    traffic = PolicyTraffic(ctx)
    ctx.offline_policy_traffic = traffic
    traffic.start(ctx)


def assert_quiet(ctx, args, poll, record) -> str:
    traffic = getattr(ctx, "offline_policy_traffic", None)
    if (not isinstance(traffic, PolicyTraffic) or traffic.controls < 1 or args.get("count") != 0
            or not (args.get("path") in _PATHS and "url_contains" not in args
                    or args.get("url_contains") == _PREFIX and "path" not in args)):
        raise StepError("Only the isolated offline policy resources can be checked")

    def read():
        # Pump Playwright events even while polling for a zero count.
        ctx.page.wait_for_timeout(10)
        traffic.check(ctx)
        return []

    poll(ctx, "assert_browser_requests", args, read, lambda _: True)
    traffic.control(ctx)
    record(ctx, {"verb": "assert_browser_requests", "mode": "browser-context-and-loopback",
                 "controls": traffic.controls, "args": args, "observed": 0, "passed": True})
    return f"Browser context and loopback both observed {traffic.controls} controls and no page traffic"
