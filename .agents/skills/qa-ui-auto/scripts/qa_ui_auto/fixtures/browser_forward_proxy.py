"""Forward only the current browser fixture's own plaintext HTTP traffic."""
from __future__ import annotations

import base64
import http.client
import socket
from urllib.parse import parse_qs, urlsplit

from .browser_proxy_auth import ACCOUNT, PASSWORD


class BrowserForwardProxy:
    connected_origin: str | None = None

    def _allow_fixture_proxy(self) -> bool:
        if (self.role != "custom" or not self.owner.custom_proxy_auth_required
                or self.connected_origin is not None):
            return True
        expected = "Basic " + base64.b64encode(f"{ACCOUNT}:{PASSWORD}".encode()).decode()
        accepted = self.headers.get("Proxy-Authorization", "") == expected
        # Record only a boolean outcome. No header, URI, username or password.
        self.owner.record("proxy-auth-accepted" if accepted else "proxy-auth-denied",
                          server="custom", via="custom", role="proxy")
        if not accepted:
            self.send_response_only(407, "Proxy Authentication Required")
            self.send_header("Proxy-Authenticate", 'Basic realm="owned-qa-proxy"')
            self.send_header("Content-Length", "0")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
        return accepted

    def handle(self):
        if self.role in ("app", "custom") and getattr(self.owner, "route_proxy_kind", "http") == "socks5":
            if self.role == "custom" and getattr(self.owner, "custom_proxy_auth_required", False):
                return
            try:
                # WebKit also opens speculative connections without a request.
                self.connection.settimeout(10)
                if not self._handle_socks5():
                    return
                self.connection.settimeout(None)
            except (OSError, UnicodeDecodeError):
                return
        super().handle()

    def handle_one_request(self):
        # The HTTP server assigns raw_requestline only after readline returns.
        # A speculative WebView connection can end before its first request
        # or while waiting for the next one. Errors after the line still fail.
        self.raw_requestline = None
        try:
            return super().handle_one_request()
        except (ConnectionAbortedError, ConnectionResetError):
            if self.raw_requestline is not None:
                raise
            self.close_connection = True

    def _socks5_read(self, size: int) -> bytes:
        data = self.rfile.read(size)
        if len(data) != size:
            raise ConnectionError("short SOCKS5 message")
        return data

    def _socks5_reply(self, status: int) -> bool:
        self.wfile.write(bytes([5, status, 0, 1]) + bytes(6))
        return status == 0

    def _handle_socks5(self) -> bool:
        """Accept only a CONNECT to this fixture, then parse HTTP as for do_CONNECT."""
        version, count = self._socks5_read(2)
        if version != 5 or 0 not in self._socks5_read(count):
            self.wfile.write(b"\x05\xff")
            return False
        self.wfile.write(b"\x05\x00")
        head = self._socks5_read(4)
        if head[:3] != b"\x05\x01\x00":
            return self._socks5_reply(7)
        if head[3] == 3:
            host = self._socks5_read(self._socks5_read(1)[0]).decode("ascii")
        elif head[3] == 1:
            host = socket.inet_ntoa(self._socks5_read(4))
        else:
            return self._socks5_reply(8)
        port = int.from_bytes(self._socks5_read(2), "big")
        authority = f"{host}:{port}"
        if authority != urlsplit(self.owner.origin).netloc:
            self.owner.record("proxy-forbidden", route=self.role, target=authority)
            return self._socks5_reply(2)
        self.owner.record("connect", server=self.role, via=self.role, role="proxy")
        self.connected_origin = authority
        return self._socks5_reply(0)

    def do_CONNECT(self):
        # Support clients that request an HTTP CONNECT tunnel even for plain
        # HTTP. Acknowledge only this case's exact origin. Never relay raw
        # bytes or let a client choose the upstream socket or protocol.
        if (self.role == "origin" or self.connected_origin is not None
                or self.path != urlsplit(self.owner.origin).netloc):
            self.close_connection = True
            self.owner.record("connect-refused", server=self.role, role="proxy")
            try:
                self.send_error(403)
            except (ConnectionAbortedError, ConnectionResetError, BrokenPipeError):
                # WebView2 may close as soon as it reads the 403 headers.
                # Only the denial body is expendable. Never relay or retry.
                pass
            return
        if not self._allow_fixture_proxy():
            return
        self.owner.record("connect", server=self.role, via=self.role, role="proxy")
        self.send_response_only(200, "Connection Established")
        self.end_headers()
        self.connected_origin = self.path
        self.close_connection = False

    def _handle_proxy(self, method: str, target) -> None:
        if not self._allow_fixture_proxy():
            return
        owner = self.owner
        route = self.role
        # A CONNECT client sends origin-form requests on this connection.
        # Resolve these only against the same verified loopback fixture.
        if self.connected_origin and self.path.startswith("/") and not self.path.startswith("//"):
            if self.headers.get("Host") != self.connected_origin:
                self.send_error(403)
                return
            target = urlsplit(owner.origin + self.path)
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
        allowed = target.scheme == "http" and target.netloc == urlsplit(owner.origin).netloc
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
        connection = http.client.HTTPConnection(getattr(owner, "origin_host", "127.0.0.1"), owner.origin_port, timeout=30)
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
