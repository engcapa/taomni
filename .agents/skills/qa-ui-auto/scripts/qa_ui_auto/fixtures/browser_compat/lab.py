"""A per-case web origin. Observe actual requests and own every listening socket."""
from __future__ import annotations

import asyncio
import collections
from contextlib import AsyncExitStack
import gzip
import json
from pathlib import Path
import re
import threading
import time

from .lab_access import Access, AUTH, HTTP, INVALID, IP, PROXY, SOCKS, SYSTEM, SYSTEM_NAME, TLS, V6
from .lab_proxy import Proxies
from .monitor import until
from .package import check

CODE = re.compile("[a-z0-9-]{1,42}")
# Only markers from a generated document are kept. No request bodies, TLS
# credentials, ICE data, clipboard contents or source text enter evidence.
EVENTS = {"online", "offline", "ready", "click", "scrolled", "exact", "typing", "focus", "blur", "iframe", "message",
          "compact", "expanded", "composed", "composition-error",
          "worker", "socket", "loaded", "network", "log", "alert", "denied", "stopped", "playing",
          "blocked", "started", "failed", "private", "offer", "track", "zero", "same", "different",
          "no-track", "camera", "microphone", "display", "capture-error", "rtc", "transport",
          "iframe-transport", "worker-transport", "wt-error", "wt-unavailable", "rtc-failure", "via-relay",
          "via-host", "via-srflx", "via-prflx", "iframe-error", "worker-error", "fullscreen", "resized",
          "rejected-addresses", "unexpected-address", "udp-fallback", "http3", "tls-error", "script", "unsupported", "bridge-absent"}


class Lab:
    def __init__(self, case, *, secure=True, routes=False, paths=(), service=None):
        self.case = case
        case.preparation = "lab-access"
        self.access = Access(case, secure=secure)
        case.preparation = "lab-origin"
        self.token = self.access.token
        self.paths = set(paths)
        self.service = service
        self.rows = []
        self.notifications = []
        self.channels = set()
        self.errors = []
        self.loop = asyncio.new_event_loop()
        self.owner = threading.Thread(target=self.loop.run_forever, name="browser-comparison", daemon=True)
        self.started = time.monotonic()
        self.proxies = Proxies(self)
        self.runners = []
        self.extensions = {}
        self.results = {}
        self.geometry = None
        self.downloads = []
        self.unique = 0
        self.options = {}
        self.enabled = routes
        self.owner.start()
        case.stack.callback(self.close)
        self.perform(self.start())
        case.preparation = "scenario"
        case.lab = self
        if secure and SYSTEM_NAME == "Darwin":
            from .macos_trust import follow
            follow(case)
        for key in paths:
            self.bind(key)
        values = case.owner.values
        for prefix, port in [("http", PROXY), ("socks", SOCKS), ("auth", AUTH), ("system", SYSTEM)]:
            values["compat_" + prefix + "_port"] = str(port)

    def bind(self, key, *, path=None, host=None, secure=None, url=None):
        check(CODE.fullmatch(key), "Unknown lab address")
        self.paths.add(path or key)
        if secure is None:
            secure = self.access.secure
        if url is None:
            url = self.access.origin(host, secure=secure) + f"/{self.token}/{path or key}"
        self.case.owner.values["compat_" + key.replace("-", "_")] = url
        return url

    def perform(self, coroutine):
        return asyncio.run_coroutine_threadsafe(coroutine, self.loop).result(timeout=20)

    def close(self):
        try:
            self.perform(self.stop())
        finally:
            self.loop.call_soon_threadsafe(self.loop.stop)
            self.owner.join(timeout=5)
            check(not self.owner.is_alive(), "The comparison server did not exit")
            self.loop.close()
        self.case.record("local-endpoints", self.summary())
        check(not self.errors and not self.channels, "Unexpected traffic or incomplete lab cleanup")

    def summary(self):
        return dict(http=dict(collections.Counter(r["route"] for r in self.rows)),
                    proxy=dict(collections.Counter(self.proxies.connects)),
                    events=dict(collections.Counter(key for _, key in self.notifications)),
                    failures=len(self.errors), sockets=len(self.channels))

    async def start(self):
        from aiohttp import web
        app = web.Application(client_max_size=128 * 1024)
        app.router.add_route("*", "/{token}/{task}", self.handle)
        app.router.add_get("/favicon.ico", lambda request: web.Response(status=204))
        runner = web.AppRunner(app, access_log=None, shutdown_timeout=1, handle_signals=False)
        await runner.setup()
        self.runners.append(runner)
        if self.case.number in (14, 30, 33):
            await web.TCPSite(runner, "127.0.0.1", HTTP).start()
        for address in (IP, V6):
            await web.TCPSite(runner, address, HTTP).start()
            if self.access.secure:
                await web.TCPSite(runner, address, TLS, ssl_context=self.access.tls).start()
                await web.TCPSite(runner, address, INVALID, ssl_context=self.access.invalid).start()
        if self.enabled:
            self.case.preparation = "lab-proxies"
            await self.proxies.start()
        if self.service:
            self.case.preparation = "lab-service"
            await self.service.start(self)

    async def stop(self):
        # Retain the service veto even when setup failed. A partially started
        # service must not prevent the other listeners from being released.
        async with AsyncExitStack() as cleanup:
            cleanup.push_async_callback(self._stop_tasks)
            for runner in reversed(self.runners):
                cleanup.push_async_callback(runner.cleanup)
            cleanup.push_async_callback(self.proxies.close)
            for ws in list(self.channels):
                cleanup.push_async_callback(ws.close)
            if self.service:
                cleanup.push_async_callback(self.service.stop)

    async def _stop_tasks(self):
        other = [t for t in asyncio.all_tasks(self.loop) if t is not asyncio.current_task()]
        for task in other:
            task.cancel()
        if other:
            await asyncio.gather(*other, return_exceptions=True)
        await self.loop.shutdown_asyncgens()
        await self.loop.shutdown_default_executor()

    def healthy(self):
        check(not self.errors, "A controlled endpoint rejected unexpected requests or evidence")

    def count(self, key, route=None):
        return sum(r["task"] == key and (not route or r["route"] == route) for r in self.rows)

    def seen(self, key, event):
        return self.notifications.count((key, event))

    def wait(self, key, event="ready", minimum=1, seconds=24):
        until(lambda: self.healthy() or self.seen(key, event) >= minimum,
              f"Missing controlled {key} {event} receipt", seconds)
        return self.seen(key, event)

    async def handle(self, request):
        from aiohttp import web
        # Only the proxy, never a controlled web origin, may receive the
        # relay or upstream credentials. Do not include header contents in
        # failed receipts, even when the requested task is unrecognized.
        if "Proxy-Authorization" in request.headers:
            self.errors.append("proxy credentials reached an origin")
            return web.Response(status=403)
        key = request.match_info["task"]
        if request.match_info["token"] != self.token or not CODE.fullmatch(key):
            self.errors.append("unowned request")
            return web.Response(status=404)
        if request.transport is None:
            raise asyncio.CancelledError
        local, remote = (request.transport.get_extra_info(k)[:2] for k in ("sockname", "peername"))
        if local[1] == INVALID:
            self.errors.append("invalid certificate accepted")
            return web.Response(status=403)
        route = self.proxies.routes.get(remote, "direct")
        milestone = re.search(r"\bChrome/(\d{1,3})\.", request.headers.get("User-Agent", ""))
        self.rows.append(dict(task=key, method=request.method, v6=local[0] == V6, tls=request.secure,
                              milestone=int(milestone[1]) if milestone else None,
                              route=route, seq=len(self.rows)+1))
        try:
            if key == "mark" and request.method == "POST":
                value = (await request.read()).decode("ascii")
                parts = value.split(".")
                if len(parts) == 3 and parts[:2] == ["graphics", "failed"]:
                    from .graphics import failure_marker
                    failure_marker(self, route, parts.pop())
                check(len(parts) == 2 and parts[0] in self.paths and parts[1] in EVENTS,
                      "The page emitted an unrecognized receipt")
                self.notifications.append(tuple(parts))
                return web.Response(status=204)
            if key == "bluejay" and request.method == "GET":
                return web.Response(text="observed")
            if key == "geometry" and request.method == "POST":
                info = json.loads(await request.read())
                check(isinstance(info, dict) and set(info) == {"x", "y", "moved", "zoomed"}
                      and all(type(info[k]) is int and abs(info[k]) < 8192 for k in ("x", "y"))
                      and all(type(info[k]) is bool for k in ("moved", "zoomed")),
                      "Invalid synthetic viewport receipt")
                self.geometry = info
                return web.Response(status=204)
            if key == "socket":
                ws = web.WebSocketResponse(max_msg_size=256)
                await ws.prepare(request)
                self.channels.add(ws)
                try:
                    observer = getattr(self, "navigation_socket", None)
                    if observer and self.case.number in (2, 33) and self.count("socket") == 1:
                        await observer.exchange(ws, request.transport, route, self.token)
                        return ws
                    async for msg in ws:
                        check(msg.data == "open-" + self.token, "Unexpected websocket payload")
                        await ws.send_str("answer-" + self.token)
                finally:
                    self.channels.discard(ws)
                return ws
            if key in self.extensions:
                return await self.extensions[key](request, route)
            if key == "worker-js":
                return web.Response(text='postMessage("worker-'+self.token+'")', content_type="text/javascript")
            if key == "bounce":
                raise web.HTTPFound(location=f"/{self.token}/direct")
            if key == "post-target" and request.method != "POST":
                self.errors.append("POST was replayed")
                return web.Response(status=405)
            if key not in self.paths:
                self.errors.append("undeclared resource")
                return web.Response(status=404)
            return await self.document(key, request)
        except (web.HTTPException, ConnectionError, asyncio.CancelledError):
            raise
        except Exception as exc:
            self.errors.append(type(exc).__name__)
            return web.Response(status=500)

    async def document(self, key, request):
        from aiohttp import web
        if key == "delayed":
            await asyncio.sleep(3)
        self.unique += 1
        args = {"token": self.token, "task": key, "stamp": self.unique,
                "cross": self.access.origin(IP, secure=self.access.secure),
                "base": f"/{self.token}/"}
        args.update(self.options.get(key, {}))
        if key == "duet":
            args["entry"] = ("magnolia", "lilac")[self.count(key)-1]
        if self.service and key != "restricted":
            args.update(self.service.config(key))
        html = (Path(__file__).with_name("document.html").read_text(encoding="utf-8")
                .replace("$PARAMETERS", json.dumps(args, ensure_ascii=True, separators=(",", ":")))
                .replace("$TOKEN", self.token).replace("$TASK", key).replace("$STAMP", str(self.unique)))
        # The direct-to-IP check tests a *discarded* document. A cacheable
        # page can remain frozen in Chromium's history with its socket alive.
        # Keep ordinary history and the other sockets cacheable. Do not close
        # the socket from here or script, or change browser cache settings.
        discard = key == "direct" and args.get("observeHistory") and self.case.number in (2, 33)
        headers = {"Cache-Control": "no-store" if key == "no-store" or discard else
                   "public, max-age=300" if key == "cached" else "no-cache"}
        encoding = "gb18030" if key == "legacy" else "utf-8"
        html = html.replace("$ENCODING", encoding)
        if key == "oversize":
            html += "<!--" + "x" * (4 * 1024 * 1024) + "-->"
        raw = html.encode(encoding)
        headers["Content-Type"] = "text/html; charset=" + encoding
        if key == "gzip":
            headers["Content-Encoding"] = "gzip"
            raw = gzip.compress(raw)
        if key == "chunked":
            output = web.StreamResponse(headers=headers)
            output.enable_chunked_encoding()
            await output.prepare(request)
            for i in range(0, len(raw), 73):
                await output.write(raw[i:i+73])
            await output.write_eof()
            return output
        return web.Response(body=raw, headers=headers)
