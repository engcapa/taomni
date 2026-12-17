"""Loopback HTTP origin and forward proxies for the browser QA fixture.

Native mode proves real navigation, identity, download, proxy/route and
stream/WebSocket behaviour from this independent server log.  Browser mode
never starts or contacts these servers; it only uses the page metadata to seed
the trusted shell's simulated browser stub.
"""
from __future__ import annotations

import base64
import hashlib
import http.client
import json
import select
import socket
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from . import browser_pages as pages

WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
AUTH_COOKIE = "browser_qa_session"
AUTH_ALIAS = "browser_qa_auth"
PERSIST_COOKIE = "qa_persist"
SESSION_COOKIE = "qa_session"


def parse_cookies(header: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for part in (header or "").split(";"):
        name, sep, value = part.partition("=")
        if sep and name.strip():
            result[name.strip()] = value.strip()
    return result


def digest_headers(body: bytes) -> list[tuple[str, str]]:
    digest = hashlib.sha256(body).digest()
    legacy = base64.b64encode(digest).decode("ascii")
    structured = "sha-256=:" + legacy + ":"
    return [("Content-Digest", structured), ("Digest", "sha-256=" + legacy)]


def _safe_next(value: str | None, default: str = "/") -> str:
    if not value or not value.startswith("/") or value.startswith("//") or "\r" in value or "\n" in value:
        return default
    return value


def _is_auth_next(path: str) -> bool:
    return path.startswith("/download/") or path.startswith("/auth/")


def _frame(opcode: int, payload: bytes) -> bytes:
    head = bytearray([0x80 | opcode])
    length = len(payload)
    if length < 126:
        head.append(length)
    elif length < 65536:
        head.append(126)
        head.extend(length.to_bytes(2, "big"))
    else:
        head.append(127)
        head.extend(length.to_bytes(8, "big"))
    return bytes(head) + payload


def _ws_payloads(buffer: bytearray) -> tuple[list[tuple[int, bytes]], bool]:
    """Parse as many masked client frames as available; return (frames, closed)."""
    frames: list[tuple[int, bytes]] = []
    while len(buffer) >= 2:
        first, second = buffer[0], buffer[1]
        opcode = first & 0x0F
        masked = bool(second & 0x80)
        length = second & 0x7F
        offset = 2
        if length == 126:
            if len(buffer) < 4:
                break
            length = int.from_bytes(buffer[2:4], "big")
            offset = 4
        elif length == 127:
            if len(buffer) < 10:
                break
            length = int.from_bytes(buffer[2:10], "big")
            offset = 10
        mask_len = 4 if masked else 0
        if len(buffer) < offset + mask_len + length:
            break
        mask = bytes(buffer[offset:offset + mask_len]) if masked else b""
        payload = bytes(buffer[offset + mask_len:offset + mask_len + length])
        if masked:
            payload = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
        del buffer[:offset + mask_len + length]
        frames.append((opcode, payload))
        if opcode == 0x8:
            return frames, True
    return frames, False


class BrowserServers:
    """Origin plus app/custom/system forward-proxy listeners for one case."""

    def __init__(self, directory: Path, nonce: str):
        self.directory, self.nonce = directory, nonce
        self.origin_port = 0
        self.origin = ""
        self.proxy_ports: dict[str, int] = {}
        self.proxy_origins: dict[str, str] = {}
        self.persist_token = "persist-" + nonce[:20]
        self.session_token = "session-" + nonce[:20]
        self.auth_active = False
        self.one_time_tokens: dict[str, bool] = {}
        self.path_counts: dict[str, int] = {}
        self.log = directory / "browser-site.jsonl"
        self.log.write_text("", encoding="utf-8")
        self.lock = threading.Lock()
        self.stopping = threading.Event()
        self._seq = 0
        self.connections: set[socket.socket] = set()
        self.servers: list[ThreadingHTTPServer] = []
        self.threads: list[threading.Thread] = []
        self._start()

    # ── lifecycle ───────────────────────────────────────────────────────
    def _start(self) -> None:
        for role in ("origin", "app", "custom", "system"):
            server = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
            server.daemon_threads = True
            server.owner = self  # type: ignore[attr-defined]
            server.role = role  # type: ignore[attr-defined]
            self.servers.append(server)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            self.threads.append(thread)
        origin = self.servers[0]
        self.origin_port = origin.server_port
        self.origin = f"http://127.0.0.1:{self.origin_port}"
        for server in self.servers[1:]:
            role = server.role  # type: ignore[attr-defined]
            self.proxy_ports[role] = server.server_port
            self.proxy_origins[role] = f"http://127.0.0.1:{server.server_port}"

    def close(self) -> None:
        self.stopping.set()
        with self.lock:
            sockets = list(self.connections)
        for connection in sockets:
            try:
                connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
        for server in self.servers:
            server.shutdown()
            server.server_close()
        for thread in self.threads:
            thread.join(5)

    # ── observation helpers ─────────────────────────────────────────────
    def record(self, event: str, **fields) -> None:
        with self.lock:
            if event == "request":
                self._seq += 1
                fields["seq"] = self._seq
            line = json.dumps({"event": event, "time": time.monotonic(), **fields}, ensure_ascii=False)
            with self.log.open("a", encoding="utf-8") as stream:
                stream.write(line + "\n")

    def bump_count(self, key: str) -> int:
        with self.lock:
            value = self.path_counts.get(key, 0) + 1
            self.path_counts[key] = value
            return value

    def identity(self, headers) -> dict:
        cookies = parse_cookies(headers.get("Cookie", ""))
        auth_cookie = cookies.get(AUTH_COOKIE) == self.nonce or cookies.get(AUTH_ALIAS) == self.nonce
        auth = auth_cookie and self.auth_active
        stale_auth = auth_cookie and not self.auth_active
        persist = cookies.get(PERSIST_COOKIE) == self.persist_token
        session = cookies.get(SESSION_COOKIE) == self.session_token
        kinds = [name for name, ok in (("auth", auth), ("persist", persist), ("session", session)) if ok]
        has_cookie = bool(headers.get("Cookie"))
        return {
            "cookie": has_cookie,
            "has_cookie": has_cookie,
            "cookies": sorted(cookies),
            "auth": auth,
            "stale_auth": stale_auth,
            "cookie_valid": bool(auth or persist or session),
            "persist": persist,
            "session": session,
            "identity": "+".join(kinds) if kinds else "anonymous",
            "authorization": bool(headers.get("Authorization")),
        }

    def new_one_time_token(self) -> str:
        token = hashlib.sha256(f"{self.nonce}:{time.monotonic_ns()}".encode()).hexdigest()[:32]
        with self.lock:
            self.one_time_tokens[token] = False
        return token

    def consume_one_time(self, token: str) -> bool:
        with self.lock:
            if not token or token not in self.one_time_tokens or self.one_time_tokens[token]:
                return False
            self.one_time_tokens[token] = True
            return True


class _Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: ThreadingHTTPServer

    def log_message(self, *_):
        pass

    @property
    def owner(self) -> BrowserServers:
        return self.server.owner  # type: ignore[attr-defined]

    @property
    def role(self) -> str:
        return self.server.role  # type: ignore[attr-defined]

    def do_GET(self):
        self._handle("GET")

    def do_HEAD(self):
        self._handle("HEAD")

    def do_POST(self):
        self._handle("POST")

    def do_PUT(self):
        self._handle("PUT")

    def do_PATCH(self):
        self._handle("PATCH")

    def do_DELETE(self):
        self._handle("DELETE")

    def do_OPTIONS(self):
        self._handle("OPTIONS")

    # ── response helpers ────────────────────────────────────────────────
    def _write(self, status: int, body: bytes, ctype: str | None, headers: list[tuple[str, str]],
               *, no_length: bool = False, method: str = "GET") -> None:
        self.send_response(status)
        if ctype:
            self.send_header("Content-Type", ctype)
        for key, value in headers:
            self.send_header(key, value)
        if not no_length:
            self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        if method != "HEAD" and body:
            self.wfile.write(body)
            self.wfile.flush()

    def _finish(self, base: dict, method: str, status: int, body: bytes, ctype: str | None = "text/html; charset=utf-8",
                headers: list[tuple[str, str]] | None = None, *, no_length: bool = False,
                events: list[tuple[str, dict]] | None = None) -> None:
        request = {**base, "status": status}
        self.owner.record("request", **request)
        cancelled = False
        sent = 0
        try:
            self._write(status, body, ctype, headers or [], no_length=no_length, method=method)
            sent = 0 if method == "HEAD" else len(body)
        except OSError:
            cancelled = True
        self.owner.record("response", seq=request.get("seq"), status=status, path=base.get("path"),
                          method=method, bytes_sent=sent, cancelled=cancelled,
                          server=base.get("server"), via=base.get("via"))
        for name, fields in events or []:
            self.owner.record(name, **{k: v for k, v in fields.items() if v is not None})

    def _read_body(self) -> bytes:
        try:
            length = int(self.headers.get("Content-Length", "0") or "0")
        except ValueError:
            length = 0
        if length <= 0:
            return b""
        return self.rfile.read(min(length, 1_048_576))

    # ── dispatch ────────────────────────────────────────────────────────
    def _handle(self, method: str) -> None:
        target = urlsplit(self.path)
        if self.role != "origin":
            self._handle_proxy(method, target)
            return
        self._handle_origin(method, target)

    def _origin_base(self, method: str, target, body: bytes = b"") -> dict:
        via = (self.headers.get("X-QA-Route", "direct") or "direct").strip().lower()
        if via not in ("app", "custom", "system"):
            via = "direct"
        query = parse_qs(target.query, keep_blank_values=True)
        base = {
            "method": method, "path": target.path or "/", "query": target.query,
            "server": "origin", "role": "origin", "via": via, "forwarded": via != "direct",
            "range": self.headers.get("Range") or None,
            "if_range": self.headers.get("If-Range") or None,
            **self.owner.identity(self.headers),
        }
        if "tag" in query:
            base["tag"] = query["tag"][0]
        if "kind" in query:
            base["kind"] = query["kind"][0]
        if body:
            base["body_len"] = len(body)
        return base

    def _handle_origin(self, method: str, target) -> None:
        body = self._read_body() if method in ("POST", "PUT", "PATCH", "DELETE") else b""
        base = self._origin_base(method, target, body)
        path = base["path"]
        query = parse_qs(target.query, keep_blank_values=True)
        if method == "HEAD":
            method_for_routes = "GET"
        else:
            method_for_routes = method

        if path == "/ws":
            self._origin_ws(base, method)
            return
        if path == "/stream":
            if method_for_routes != "GET":
                self._finish(base, method, 405, b"GET only", "text/plain")
                return
            self._origin_stream(base, method, query)
            return
        if path == "/download" or path.startswith("/download/"):
            if method_for_routes != "GET":
                self._finish(base, method, 405, b"GET only", "text/plain")
                return
            self._origin_download(base, method, target, query)
            return
        if path == "/auth/download":
            if method_for_routes != "GET":
                self._finish(base, method, 405, b"GET only", "text/plain")
                return
            self._origin_auth_download(base, method)
            return
        if path in ("/login", "/login-page"):
            self._origin_login(base, method, query)
            return
        if path == "/logout":
            self._origin_logout(base, method, query)
            return
        if path == "/auth/expire":
            self.owner.auth_active = False
            location = _safe_next(query.get("next", ["/"])[0])
            self._finish(base, method, 302, b"", None, [("Location", location)],
                         events=[("auth-expired", {"path": "/auth/expire"})])
            return
        if path.startswith("/cookie/"):
            self._origin_cookie(base, method, path, query)
            return
        if path.startswith("/one-time"):
            self._origin_one_time(base, method, target, query)
            return
        if path.startswith("/export"):
            self._origin_export(base, method, body, target, query)
            return
        if path.startswith("/icons/"):
            self._finish(base, method, 200, pages.PNG, "image/png")
            return
        if path in ("/isolation-report", "/cookie-report", "/permission-report"):
            self._finish(base, method, 200, b"ok", "text/plain")
            return
        # Controlled static pages.
        if method_for_routes != "GET":
            self._finish(base, method, 405, b"GET only", "text/plain")
            return
        if path == "/error":
            self._finish(base, method, 500, pages.page("/error", self.owner.origin, self.owner.nonce).encode(),
                         "text/html; charset=utf-8")
            return
        if path == "/redirect":
            self._finish(base, method, 302, b"", None, [("Location", "/b")], events=[("redirect", {"location": "/b"})])
            return
        if path == "/slow":
            self._origin_slow_page(base, method)
            return
        if path == "/downloads":
            html = pages.downloads_page(self.owner.origin, self.owner.nonce)
        elif path == "/one-time":
            token = self.owner.new_one_time_token()
            html = pages.one_time_page(self.owner.origin, token)
        elif path == "/export":
            html = pages.export_page(self.owner.origin)
        elif path == "/probe-page":
            html = pages.probe_page(self.owner.origin, self.owner.nonce)
        elif path in ("/one", "/two", "/three"):
            html = pages.simple_page(path, self.owner.nonce)
        elif path in pages.PAGES:
            html = pages.page(path if path != "/search" else self.path, self.owner.origin, self.owner.nonce)
        else:
            html = pages.page(path, self.owner.origin, self.owner.nonce)
        self._finish(base, method, 200, html.encode("utf-8"), "text/html; charset=utf-8")

    def _origin_slow_page(self, base: dict, method: str) -> None:
        self.owner.record("request", **base)
        time.sleep(2.5)
        body = pages.page("/slow", self.owner.origin, self.owner.nonce).encode("utf-8")
        try:
            self._write(200, body, "text/html; charset=utf-8", [], method=method)
            cancelled = False
        except OSError:
            cancelled = True
        self.owner.record("response", seq=base.get("seq"), status=200, path="/slow", method=method,
                          bytes_sent=0 if cancelled or method == "HEAD" else len(body), cancelled=cancelled,
                          server="origin", via=base.get("via"))

    # ── streaming & WebSocket ───────────────────────────────────────────
    def _origin_stream(self, base: dict, method: str, query) -> None:
        tag = query.get("tag", [""])[0]
        request = {**base, "status": 200, "tag": tag}
        self.owner.record("request", **request)
        self.owner.record("stream-open", tag=tag, path="/stream", server="origin", via=base["via"])
        chunks, closed = 0, "server-stopping"
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Transfer-Encoding", "chunked")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            with self.owner.lock:
                self.owner.connections.add(self.connection)
            while not self.owner.stopping.is_set():
                chunks += 1
                chunk = f"tick {tag} {chunks}\n".encode("utf-8")
                try:
                    self.wfile.write(f"{len(chunk):x}\r\n".encode("ascii") + chunk + b"\r\n")
                    self.wfile.flush()
                except OSError:
                    closed = "client-closed"
                    break
                self.owner.record("stream-chunk", tag=tag, path="/stream", index=chunks,
                                  bytes=len(chunk), server="origin", via=base["via"])
                if select.select([self.connection], [], [], 0)[0]:
                    try:
                        if not self.connection.recv(1, socket.MSG_PEEK):
                            closed = "client-closed"
                            break
                    except OSError:
                        closed = "client-closed"
                        break
                time.sleep(0.2)
            if closed == "server-stopping":
                try:
                    self.wfile.write(b"0\r\n\r\n")
                    self.wfile.flush()
                except OSError:
                    closed = "client-closed"
            else:
                try:
                    self.connection.shutdown(socket.SHUT_WR)
                except OSError:
                    pass
        finally:
            with self.owner.lock:
                self.owner.connections.discard(self.connection)
        self.owner.record("stream-closed", tag=tag, path="/stream", reason=closed, chunks=chunks,
                          server="origin", via=base["via"])
        self.owner.record("response", seq=base.get("seq"), status=200, path="/stream", method=method,
                          bytes_sent=chunks, cancelled=closed == "client-closed", server="origin", via=base["via"])

    def _origin_ws(self, base: dict, method: str) -> None:
        upgrade = (self.headers.get("Upgrade", "") or "").lower()
        key = self.headers.get("Sec-WebSocket-Key", "")
        tag = base.get("tag") or ""
        if method != "GET" or upgrade != "websocket" or not key:
            self._finish({**base, "status": 426}, method, 426, b"WebSocket upgrade required", "text/plain",
                         [("Upgrade", "websocket"), ("Connection", "Upgrade")])
            return
        accept = base64.b64encode(hashlib.sha1((key + WS_GUID).encode("ascii")).digest()).decode("ascii")
        request = {**base, "status": 101, "tag": tag}
        self.owner.record("request", **request)
        self.owner.record("ws-open", tag=tag, path="/ws", server="origin", via=base["via"])
        self.close_connection = True
        ticks, messages = 0, 0
        closed = "client-closed"
        buffer = bytearray()
        try:
            raw = (
                "HTTP/1.1 101 Switching Protocols\r\n"
                "Upgrade: websocket\r\n"
                "Connection: Upgrade\r\n"
                f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
            )
            self.wfile.write(raw.encode("ascii"))
            self.wfile.flush()
            with self.owner.lock:
                self.owner.connections.add(self.connection)
            last_tick = 0.0
            self.connection.settimeout(0.05)
            while not self.owner.stopping.is_set():
                now = time.monotonic()
                if now - last_tick >= 0.25:
                    ticks += 1
                    last_tick = now
                    payload = f"tick {tag} {ticks}".encode("utf-8")
                    try:
                        self.wfile.write(_frame(0x1, payload))
                        self.wfile.flush()
                    except OSError:
                        closed = "client-closed"
                        break
                    self.owner.record("ws-tick", tag=tag, path="/ws", index=ticks, server="origin", via=base["via"])
                try:
                    chunk = self.rfile.read1(4096)
                except (socket.timeout, TimeoutError):
                    continue
                except OSError:
                    closed = "client-closed"
                    break
                if not chunk:
                    closed = "client-closed"
                    break
                buffer.extend(chunk)
                frames, want_close = _ws_payloads(buffer)
                for opcode, payload in frames:
                    if opcode == 0x1:
                        messages += 1
                        self.owner.record("ws-message", tag=tag, path="/ws", bytes=len(payload),
                                          server="origin", via=base["via"])
                    elif opcode == 0x8:
                        closed = "client-closed"
                        want_close = True
                    elif opcode == 0x9:
                        try:
                            self.wfile.write(_frame(0xA, payload))
                            self.wfile.flush()
                        except OSError:
                            closed = "client-closed"
                            want_close = True
                if want_close:
                    break
            try:
                self.wfile.write(_frame(0x8, b""))
                self.wfile.flush()
            except OSError:
                pass
        except OSError:
            closed = "client-closed"
        finally:
            with self.owner.lock:
                self.owner.connections.discard(self.connection)
            try:
                self.connection.settimeout(None)
            except OSError:
                pass
        self.owner.record("ws-close", tag=tag, path="/ws", reason=closed, ticks=ticks, messages=messages,
                          server="origin", via=base["via"])

    # ── downloads ───────────────────────────────────────────────────────
    def _origin_download(self, base: dict, method: str, target, query) -> None:
        path = base["path"]
        if path == "/download":
            self._finish(base, method, 200, pages.DOWNLOAD_BYTES, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.DOWNLOAD_NAME}"'),
                          ("ETag", pages.ETAG_PUBLIC), ("Last-Modified", pages.LAST_MODIFIED),
                          ("Accept-Ranges", "bytes"), *digest_headers(pages.DOWNLOAD_BYTES)],
                         events=[("download-served", {"path": path, "size": len(pages.DOWNLOAD_BYTES)})])
            return
        if path == "/download/no-length":
            self._origin_no_length(base, method, query)
            return
        if path == "/download/html":
            self._finish(base, method, 200, pages.HTML_DOWNLOAD_BYTES, "text/html; charset=utf-8",
                         [("Content-Disposition", f'attachment; filename="{pages.HTML_NAME}"'),
                          ("ETag", pages.ETAG_HTML), ("Last-Modified", pages.LAST_MODIFIED),
                          *digest_headers(pages.HTML_DOWNLOAD_BYTES)])
            return
        if path == "/download/login-redirect":
            self._finish(base, method, 302, b"", None,
                         [("Location", "/login?next=/download/login-redirect"),
                          ("Content-Disposition", f'attachment; filename="{pages.PAYLOAD_META["login_page"]["name"]}"')],
                         events=[("login-redirect", {"path": path})])
            return
        if path == "/download/changing":
            ordinal = self.owner.bump_count("/download/changing")
            if ordinal <= 1:
                body, etag = pages.CHANGED_A_BYTES, pages.ETAG_CHANGED_A
            else:
                body, etag = pages.CHANGED_B_BYTES, pages.ETAG_CHANGED_B
            self._finish(base, method, 200, body, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.CHANGED_NAME}"'),
                          ("ETag", etag), ("Last-Modified", pages.LAST_MODIFIED),
                          ("Accept-Ranges", "bytes"), *digest_headers(body)],
                         events=[("validator-changed", {"path": path, "ordinal": ordinal, "etag": etag})] if ordinal > 1 else [])
            return
        if path == "/download/slow":
            self._origin_slow(base, method, query, changed=False)
            return
        if path == "/download/slow-changed":
            self._origin_slow(base, method, query, changed=True)
            return
        if path == "/download/range":
            self._origin_range(base, method, query)
            return
        if path.startswith("/download/"):
            self._finish(base, method, 404, b"unknown download fixture", "text/plain")
            return
        self._finish(base, method, 404, b"unknown download fixture", "text/plain")

    def _origin_no_length(self, base: dict, method: str, query) -> None:
        chunks = max(1, int(query.get("chunks", ["1"])[0]))
        delay_ms = max(0, int(query.get("delay_ms", ["0"])[0]))
        request = {**base, "status": 200}
        self.owner.record("request", **request)
        body = pages.NOLENGTH_BYTES
        size = max(1, -(-len(body) // chunks))
        sent, cancelled = 0, False
        try:
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", f'attachment; filename="{pages.NOLENGTH_NAME}"')
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            with self.owner.lock:
                self.owner.connections.add(self.connection)
            if method != "HEAD":
                for offset in range(0, len(body), size):
                    if self.owner.stopping.is_set():
                        cancelled = True
                        break
                    piece = body[offset:offset + size]
                    self.wfile.write(piece)
                    self.wfile.flush()
                    sent += len(piece)
                    if delay_ms:
                        time.sleep(delay_ms / 1000.0)
        except OSError:
            cancelled = True
        finally:
            with self.owner.lock:
                self.owner.connections.discard(self.connection)
        self.owner.record("response", seq=base.get("seq"), status=200, path="/download/no-length", method=method,
                          bytes_sent=sent, cancelled=cancelled, chunks=chunks, server="origin", via=base.get("via"))
        if cancelled:
            self.owner.record("download-cancelled", path="/download/no-length", bytes_sent=sent,
                              server="origin", via=base.get("via"))

    def _origin_auth_download(self, base: dict, method: str) -> None:
        if base.get("auth"):
            self._finish(base, method, 200, pages.AUTH_DOWNLOAD_BYTES, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.AUTH_NAME}"'),
                          ("ETag", pages.ETAG_AUTH), ("Last-Modified", pages.LAST_MODIFIED),
                          *digest_headers(pages.AUTH_DOWNLOAD_BYTES)],
                         events=[("download-served", {"path": "/auth/download", "size": len(pages.AUTH_DOWNLOAD_BYTES)})])
            return
        self._finish(base, method, 302, b"", None,
                     [("Location", "/login?next=/auth/download"),
                      ("Content-Disposition", f'attachment; filename="{pages.AUTH_NAME}"')],
                     events=[("auth-required-redirect", {"path": "/auth/download"})])

    def _range_of(self, header: str, total: int) -> tuple[int, int] | None | str:
        """Return (start, end), None when no Range header, or 'invalid'."""
        if not header:
            return None
        value = header.strip()
        if not value.lower().startswith("bytes="):
            return "invalid"
        spec = value[6:].split(",", 1)[0].strip()
        start_text, sep, end_text = spec.partition("-")
        if not sep:
            return "invalid"
        try:
            if start_text == "":
                length = int(end_text)
                if length <= 0:
                    return "invalid"
                start, end = max(0, total - length), total - 1
            else:
                start = int(start_text)
                end = int(end_text) if end_text else total - 1
        except ValueError:
            return "invalid"
        if start < 0 or end < start or start >= total:
            return "invalid"
        return start, min(end, total - 1)

    def _origin_range(self, base: dict, method: str, query) -> None:
        mode = query.get("mode", ["default"])[0]
        header = base.get("range") or ""
        if_range = base.get("if_range") or ""
        if mode == "changed":
            ordinal = self.owner.bump_count("/download/range")
            body, etag = (pages.CHANGED_A_BYTES, pages.ETAG_CHANGED_A) if ordinal <= 1 else (
                pages.CHANGED_B_BYTES, pages.ETAG_CHANGED_B)
        else:
            body, etag = pages.DOWNLOAD_BYTES, pages.ETAG_RANGE
        last_modified = pages.LAST_MODIFIED
        total = len(body)
        common = [("ETag", etag), ("Last-Modified", last_modified), ("Accept-Ranges", "bytes")]
        if mode == "416":
            if header:
                self._finish(base, method, 416, b"", None,
                             [("Content-Range", f"bytes */{total}"), ("ETag", etag)],
                             events=[("range-rejected", {"path": "/download/range", "header": header, "reason": "mode-416"})])
            else:
                self._finish(base, method, 200, body, "application/octet-stream",
                             [("Content-Disposition", f'attachment; filename="{pages.RANGE_NAME}"'), *common,
                              *digest_headers(body)])
            return
        if mode == "ignore-range":
            self._finish(base, method, 200, body, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.RANGE_NAME}"'), *common,
                          *digest_headers(body)],
                         events=[("range-ignored", {"path": "/download/range", "header": header or ""})])
            return
        parsed = self._range_of(header, total)
        if parsed == "invalid":
            self._finish(base, method, 416, b"", None,
                         [("Content-Range", f"bytes */{total}"), ("ETag", etag)],
                         events=[("range-rejected", {"path": "/download/range", "header": header, "reason": "unsatisfiable"})])
            return
        if if_range and if_range not in (etag, last_modified) and parsed is not None:
            self._finish(base, method, 200, body, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.RANGE_NAME}"'), *common,
                          *digest_headers(body)],
                         events=[("range-rejected", {"path": "/download/range", "if_range": if_range, "reason": "if-range-mismatch"})])
            return
        if parsed is None:
            self._finish(base, method, 200, body, "application/octet-stream",
                         [("Content-Disposition", f'attachment; filename="{pages.RANGE_NAME}"'), *common,
                          *digest_headers(body)])
            return
        start, end = parsed
        part = body[start:end + 1]
        content_range = f"bytes {start}-{end}/{total}"
        event = {"path": "/download/range", "start": start, "end": end, "total": total}
        if mode == "bad-range":
            content_range = f"bytes {start + 1}-{end}/{total}"
            part = body[start + 1:end + 1] or part
            event["corrupt"] = True
        elif mode == "mismatch-body":
            part = (b"X" + part[1:]) if part else part
            event["corrupt"] = True
        if mode == "changed" and self.owner.path_counts.get("/download/range", 0) > 1:
            event["ordinal"] = self.owner.path_counts["/download/range"]
        self._finish(base, method, 206, part, "application/octet-stream",
                     [("Content-Disposition", f'attachment; filename="{pages.RANGE_NAME}"'),
                      ("Content-Range", content_range), *common],
                     events=[("range-served", event), ("validator-changed", {"path": "/download/range", "etag": etag})] if mode == "changed" and event.get("ordinal", 0) > 1 else [("range-served", event)])

    def _origin_slow(self, base: dict, method: str, query, *, changed: bool) -> None:
        path = base["path"]
        # Each slow endpoint has its own request counter: running the normal
        # slow download first must never advance the changed-validator scenario
        # (or vice versa), so single-case and sequential runs agree.
        ordinal = self.owner.bump_count(path)
        # Normal slow downloads always stay on v1 and answer a matching Range
        # with 206. The changed-validator endpoint keeps v1 for the native probe
        # and the fresh managed GET (ordinals 1-2), then switches to v2 at the
        # pause/resume Range request so If-Range mismatches and the resume gets
        # a full 200 re-download of the new representation.
        if changed and ordinal > 2:
            body, etag = pages.SLOW_CHANGED_BYTES, pages.ETAG_SLOW_CHANGED_B
        else:
            body, etag = pages.SLOW_DOWNLOAD_BYTES, pages.ETAG_SLOW
        total = len(body)
        header = base.get("range") or ""
        if_range = base.get("if_range") or ""
        parsed = self._range_of(header, total)
        status, payload = 200, body
        content_range = None
        if parsed == "invalid":
            self._finish(base, method, 416, b"", None,
                         [("Content-Range", f"bytes */{total}"), ("ETag", etag)],
                         events=[("range-rejected", {"path": path, "header": header})])
            return
        if parsed is not None and (not if_range or if_range in (etag, pages.LAST_MODIFIED)):
            start, end = parsed
            payload = body[start:end + 1]
            content_range = f"bytes {start}-{end}/{total}"
            status = 206
        request = {**base, "status": status, "etag": etag}
        self.owner.record("request", **request)
        if changed and ordinal > 2:
            self.owner.record("validator-changed", path=path, ordinal=ordinal, etag=etag)
        if status == 206:
            start, end = parsed  # type: ignore[misc]
            self.owner.record("range-served", path=path, start=start, end=end,
                              total=total, etag=etag, server="origin", via=base.get("via"))
        headers = [("Content-Disposition", f'attachment; filename="{pages.SLOW_NAME}"'),
                   ("ETag", etag), ("Last-Modified", pages.LAST_MODIFIED), ("Accept-Ranges", "bytes")]
        if content_range:
            headers.append(("Content-Range", content_range))
        elif status == 200:
            headers.extend(digest_headers(body))
        self.send_response(status)
        self.send_header("Content-Type", "application/octet-stream")
        for key, value in headers:
            self.send_header(key, value)
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        if method == "HEAD":
            self.owner.record("response", seq=base.get("seq"), status=status, path=path, method=method,
                              bytes_sent=0, cancelled=False, etag=etag, range=header or None,
                              if_range=if_range or None, server="origin", via=base.get("via"))
            return
        chunks = max(1, int(query.get("chunks", ["20"])[0]))
        delay_ms = max(0, int(query.get("delay_ms", ["80"])[0]))
        size = max(1, -(-len(payload) // chunks))
        sent, index, cancelled = 0, 0, False
        with self.owner.lock:
            self.owner.connections.add(self.connection)
        try:
            for offset in range(0, len(payload), size):
                if self.owner.stopping.is_set():
                    break
                piece = payload[offset:offset + size]
                self.wfile.write(piece)
                self.wfile.flush()
                sent += len(piece)
                index += 1
                if select.select([self.connection], [], [], 0)[0]:
                    try:
                        if not self.connection.recv(1, socket.MSG_PEEK):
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
            with self.owner.lock:
                self.owner.connections.discard(self.connection)
        self.owner.record("response", seq=base.get("seq"), status=status, path=path, method=method,
                          bytes_sent=sent, cancelled=cancelled, chunks=index, etag=etag,
                          range=header or None, if_range=if_range or None, server="origin", via=base.get("via"))
        if cancelled:
            self.owner.record("download-cancelled", path=path, bytes_sent=sent,
                              range=header or None, server="origin", via=base.get("via"))

    # ── auth / cookies / one-time / export ─────────────────────────────
    def _origin_login(self, base: dict, method: str, query) -> None:
        next_path = _safe_next(query.get("next", ["/"])[0], "/")
        attachment = _is_auth_next(next_path) or query.get("download", ["0"])[0] in ("1", "true")
        if query.get("set", ["0"])[0] in ("1", "true", "yes"):
            self.owner.auth_active = True
            headers = [
                ("Set-Cookie", f"{AUTH_COOKIE}={self.owner.nonce}; Path=/; HttpOnly; SameSite=Lax"),
                ("Set-Cookie", f"{AUTH_ALIAS}={self.owner.nonce}; Path=/; HttpOnly; SameSite=Lax"),
                ("Location", next_path),
            ]
            if attachment:
                headers.append(("Content-Disposition", f'attachment; filename="{pages.AUTH_NAME}"'))
            self._finish(base, method, 302, b"", None, headers,
                         events=[("auth-login", {"path": "/login", "next": next_path})])
            return
        headers = []
        if attachment:
            headers.append(("Content-Disposition", f'attachment; filename="{pages.LOGIN_ATTACHMENT_NAME}"'))
        self._finish(base, method, 200, pages.LOGIN_PAGE_HTML, "text/html; charset=utf-8", headers,
                     events=[("login-page-served", {"path": base["path"], "next": next_path})])

    def _origin_logout(self, base: dict, method: str, query) -> None:
        self.owner.auth_active = False
        location = _safe_next(query.get("next", ["/"])[0], "/")
        headers = [
            ("Set-Cookie", f"{AUTH_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
            ("Set-Cookie", f"{AUTH_ALIAS}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
            ("Location", location),
        ]
        self._finish(base, method, 302, b"", None, headers, events=[("auth-logout", {"path": "/logout"})])

    def _origin_cookie(self, base: dict, method: str, path: str, query) -> None:
        owner = self.owner
        if path == "/cookie/set":
            persist = query.get("persist", [owner.persist_token])[0]
            session = query.get("session", [owner.session_token])[0]
            ttl = int(query.get("ttl", ["86400"])[0])
            headers = []
            if persist:
                headers.append(("Set-Cookie", f"{PERSIST_COOKIE}={persist}; Path=/; Max-Age={ttl}; HttpOnly; SameSite=Lax"))
            if session:
                headers.append(("Set-Cookie", f"{SESSION_COOKIE}={session}; Path=/; HttpOnly; SameSite=Lax"))
            body = b'<!doctype html><html><head><meta charset="utf-8"><title>Cookies Set</title></head><body data-testid="browser-site-cookies-set"><h1>Cookies Set</h1></body></html>'
            self._finish(base, method, 200, body, "text/html; charset=utf-8", headers,
                         events=[("cookie-set", {"path": path})])
            return
        if path == "/cookie/check":
            ident = owner.identity(self.headers)
            headers = [("X-QA-Identity", ident["identity"]),
                       ("X-QA-Persist", "true" if ident["persist"] else "false"),
                       ("X-QA-Session", "true" if ident["session"] else "false"),
                       ("X-QA-Auth", "true" if ident["auth"] else "false")]
            title = "Cookie Identity Present" if (ident["persist"] or ident["session"] or ident["auth"]) else "Login Required"
            state = "present" if (ident["persist"] or ident["session"] or ident["auth"]) else "anonymous"
            body = (
                f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title></head>'
                f'<body data-testid="browser-site-cookie-check" data-state="{state}" data-identity="{ident["identity"]}">'
                f"<h1>{title}</h1><p>{ident['identity']}</p></body></html>"
            ).encode("utf-8")
            self._finish(base, method, 200, body, "text/html; charset=utf-8", headers,
                         events=[("cookie-check", {"identity": ident["identity"], "path": path})])
            return
        if path == "/cookie/clear":
            headers = [
                ("Set-Cookie", f"{PERSIST_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
                ("Set-Cookie", f"{SESSION_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
            ]
            if query.get("all", ["0"])[0] in ("1", "true"):
                owner.auth_active = False
                headers.extend([
                    ("Set-Cookie", f"{AUTH_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
                    ("Set-Cookie", f"{AUTH_ALIAS}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
                ])
            body = b'<!doctype html><html><head><meta charset="utf-8"><title>Cookies Cleared</title></head><body data-testid="browser-site-cookies-cleared"><h1>Cookies Cleared</h1></body></html>'
            self._finish(base, method, 200, body, "text/html; charset=utf-8", headers,
                         events=[("cookie-clear", {"path": path, "all": query.get("all", ["0"])[0] in ("1", "true")})])
            return
        if path == "/cookie/expire":
            headers = [("Set-Cookie", f"{PERSIST_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax")]
            body = b'<!doctype html><html><head><meta charset="utf-8"><title>Cookies Expired</title></head><body data-testid="browser-site-cookies-expired"><h1>Cookies Expired</h1></body></html>'
            self._finish(base, method, 200, body, "text/html; charset=utf-8", headers,
                         events=[("cookie-expire", {"path": path})])
            return
        self._finish(base, method, 404, b"unknown cookie fixture", "text/plain")

    def _origin_one_time(self, base: dict, method: str, target, query) -> None:
        path = base["path"]
        if path == "/one-time/download":
            token = query.get("token", [""])[0]
            if self.owner.consume_one_time(token):
                self._finish(base, method, 200, pages.ONETIME_DOWNLOAD_BYTES, "application/octet-stream",
                             [("Content-Disposition", f'attachment; filename="{pages.ONETIME_NAME}"'),
                              ("ETag", pages.ETAG_ONETIME), ("Last-Modified", pages.LAST_MODIFIED),
                              *digest_headers(pages.ONETIME_DOWNLOAD_BYTES)],
                             events=[("one-time-served", {"path": path})])
            else:
                self._finish(base, method, 410, b"one-time URL already used", "text/plain",
                             events=[("one-time-repeat", {"path": path})])
            return
        if path == "/one-time" and method == "GET":
            token = self.owner.new_one_time_token()
            html = pages.one_time_page(self.owner.origin, token)
            self._finish(base, method, 200, html.encode("utf-8"), "text/html; charset=utf-8")
            return
        self._finish(base, method, 404, b"unknown one-time fixture", "text/plain")

    def _origin_export(self, base: dict, method: str, body: bytes, target, query) -> None:
        path = base["path"]
        if path in ("/export", "/export/download"):
            if method == "POST":
                self._finish(base, method, 200, pages.POST_EXPORT_BYTES, "application/octet-stream",
                             [("Content-Disposition", f'attachment; filename="{pages.POST_NAME}"'),
                              ("ETag", pages.ETAG_POST), ("Last-Modified", pages.LAST_MODIFIED),
                              *digest_headers(pages.POST_EXPORT_BYTES)],
                             events=[("post-export-served", {"path": path, "body_len": len(body)})])
                return
            if method == "GET" and path == "/export":
                html = pages.export_page(self.owner.origin)
                self._finish(base, method, 200, html.encode("utf-8"), "text/html; charset=utf-8")
                return
            self._finish(base, method, 405, b"POST required", "text/plain", [("Allow", "POST")],
                         events=[("export-method-rejected", {"path": path, "method": method})])
            return
        self._finish(base, method, 404, b"unknown export fixture", "text/plain")

    # ── forward proxies ─────────────────────────────────────────────────
    def _handle_proxy(self, method: str, target) -> None:
        owner = self.owner
        route = self.role
        ident = owner.identity(self.headers)
        base = {
            "method": method, "path": target.path or "/", "query": target.query,
            "server": route, "role": "proxy", "via": route, "forwarded": True,
            "target": self.path, "range": self.headers.get("Range") or None,
            "if_range": self.headers.get("If-Range") or None, **ident,
        }
        proxy_query = parse_qs(target.query, keep_blank_values=True)
        if "tag" in proxy_query:
            base["tag"] = proxy_query["tag"][0]
        if "kind" in proxy_query:
            base["kind"] = proxy_query["kind"][0]
        body = self._read_body() if method in ("POST", "PUT", "PATCH", "DELETE") else b""
        if body:
            base["body_len"] = len(body)
        allowed = target.scheme == "http" and target.hostname == "127.0.0.1" and target.port == owner.origin_port
        if method == "CONNECT" or not allowed:
            base["status"] = 403
            owner.record("request", **base)
            owner.record("proxy-forbidden", route=route, target=self.path)
            try:
                self._write(403, b"fixture proxy only forwards its own origin", "text/plain", [], method=method)
            except OSError:
                pass
            owner.record("response", seq=base.get("seq"), status=403, path=base["path"], method=method,
                         bytes_sent=0, cancelled=False, server=route, via=route)
            return
        upstream_path = target.path or "/"
        if target.query:
            upstream_path += "?" + target.query
        headers = {"X-QA-Route": route, "Connection": "close"}
        for name in ("Cookie", "Authorization", "Range", "If-Range", "User-Agent", "Accept", "Content-Type", "Content-Length"):
            if self.headers.get(name):
                headers[name] = self.headers.get(name)
        connection = http.client.HTTPConnection("127.0.0.1", owner.origin_port, timeout=30)
        try:
            connection.request(method, upstream_path, body=body if body else None, headers=headers)
            response = connection.getresponse()
        except (OSError, http.client.HTTPException):
            base["status"] = 502
            owner.record("request", **base)
            try:
                self._write(502, b"fixture proxy could not reach origin", "text/plain", [], method=method)
            except OSError:
                pass
            owner.record("response", seq=base.get("seq"), status=502, path=base["path"], method=method,
                         bytes_sent=0, cancelled=False, server=route, via=route)
            connection.close()
            return
        base["status"] = response.status
        owner.record("request", **base)
        drop = {"connection", "transfer-encoding", "keep-alive", "proxy-authenticate", "proxy-authorization",
                "te", "trailer", "upgrade", "server", "date"}
        out_headers: list[tuple[str, str]] = []
        for key, value in response.getheaders():
            lower = key.lower()
            if lower in drop:
                continue
            if lower == "location" and value.startswith("/"):
                value = owner.origin + value
            out_headers.append((key, value))
        has_length = any(key.lower() == "content-length" for key, _ in out_headers)
        self.send_response(response.status)
        for key, value in out_headers:
            self.send_header(key, value)
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        sent, cancelled = 0, False
        if method != "HEAD":
            try:
                while True:
                    chunk = response.read(2048)
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    self.wfile.flush()
                    sent += len(chunk)
            except (OSError, http.client.HTTPException):
                cancelled = True
        response.close()
        connection.close()
        owner.record("response", seq=base.get("seq"), status=response.status, path=base["path"], method=method,
                     bytes_sent=sent, cancelled=cancelled, server=route, via=route)
        if cancelled:
            owner.record("proxy-cancelled", route=route, path=base["path"], bytes_sent=sent)
