"""Finite local HTTP CONNECT, authenticated proxy and SOCKS5 observations.

Never resolve an arbitrary name, proxy a free-form port or store the headers.
The listener can connect only to the two addresses and ports of its own lab.
"""
from __future__ import annotations

import asyncio
import base64
import hmac
import ipaddress
import secrets
from urllib.parse import urlsplit

from .lab_access import AUTH, HTTP, IP, INVALID, PROXY, SOCKS, SYSTEM, TLS, V6
from .package import check


class Proxies:
    def __init__(self, lab):
        self.lab = lab
        self.routes = {}
        self.tunnels = {}
        self.listeners = []
        self.closing = False
        self.allow_draft = False
        self.refuse = False
        self.offline = False
        self.user = "probe"
        self.secret = secrets.token_hex(16)
        self.credentials = b"Basic " + base64.b64encode((self.user + ":" + self.secret).encode())
        self.connects = []
        self.controlled_refusals = []

    async def start(self):
        for name, port in [("http", PROXY), ("socks", SOCKS), ("auth", AUTH), ("system", SYSTEM)]:
            server = await asyncio.start_server(
                lambda r, w, key=name: self.handle(r, w, key), "127.0.0.1", port, limit=32768)
            self.listeners.append(server)

    async def close(self):
        # Python 3.12 waits for accepted connections in wait_closed(). Stop
        # all listeners and retire both ends before waiting on any of them.
        self.closing = True
        for server in self.listeners:
            server.close()
        if self.tunnels:
            self.lab.errors.append("Proxy tunnel survived until teardown")
        for streams in list(self.tunnels.values()):
            for stream in streams:
                stream.close()
        for server in self.listeners:
            await server.wait_closed()

    async def connect(self, reader, writer, kind):
        header = await reader.readuntil(b"\r\n\r\n")
        first, *fields = header.split(b"\r\n")
        parts = first.decode("ascii").split()
        if len(parts) != 3 or parts[0] != "CONNECT" or parts[2] not in ("HTTP/1.0", "HTTP/1.1"):
            return None
        target = urlsplit("//" + parts[1])
        if target.username or target.password or target.path or target.query or target.fragment:
            return None
        auth = [f.partition(b":")[2].strip() for f in fields if f.lower().startswith(b"proxy-authorization:")]
        if kind == "auth":
            if len(auth) != 1 or not hmac.compare_digest(auth[0], self.credentials):
                self.connects.append("bad-password" if auth else "challenge")
                writer.write(b'HTTP/1.1 407 Proxy Authentication Required\r\n'
                             b'Proxy-Authenticate: Basic realm="browser-lab"\r\n'
                             b'Connection: close\r\nContent-Length: 0\r\n\r\n')
                await writer.drain()
                return None
        else:
            check(not auth, "Authentication escaped its own test proxy")
        return target.hostname, target.port

    async def socks(self, reader, writer):
        head = await reader.readexactly(2)
        if head[0] != 5 or not head[1] or 0 not in await reader.readexactly(head[1]):
            return None
        writer.write(b"\x05\x00")
        await writer.drain()
        request = await reader.readexactly(4)
        if request[:3] != b"\x05\x01\x00":
            return None
        if request[3] == 3:
            length = (await reader.readexactly(1))[0]
            host = (await reader.readexactly(length)).decode("ascii")
        elif request[3] in (1, 4):
            host = str(ipaddress.ip_address(await reader.readexactly(4 if request[3] == 1 else 16)))
        else:
            return None
        return host, int.from_bytes(await reader.readexactly(2), "big")

    async def handle(self, reader, writer, kind):
        upstream = None
        ident = id(writer)
        known = None
        pending = []
        try:
            if self.closing:
                return
            if kind == "system":
                # Ignore unrelated background checks. Never forward or log
                # any request line or proxy credential.
                async with asyncio.timeout(4):
                    first = (await reader.readuntil(b"\r\n")).lower()
                if any(name.encode("ascii") in first for name in (self.lab.access.name, IP, V6)):
                    self.connects.append("system")
                return
            if self.offline:
                self.connects.append("offline")
                writer.transport.abort()
                return
            async with asyncio.timeout(8):
                dest = await (self.socks(reader, writer) if kind == "socks"
                              else self.connect(reader, writer, kind))
                if not dest:
                    return
                name, port = dest
                if self.allow_draft and kind == "auth" and (name, port) == ("www.google.com", 443):
                    # A single Settings connectivity check ends at this
                    # authenticated loopback stub. Never resolve or forward it.
                    self.allow_draft = False
                    self.connects.append("draft-only")
                    writer.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    await writer.drain()
                    return
                ports = (HTTP,) if kind == "socks" and not self.lab.access.secure else (TLS, INVALID)
                if self.refuse and name == self.lab.access.name and port == TLS:
                    self.controlled_refusals.append(kind)
                if name not in (self.lab.access.name, IP, V6) or port not in ports or self.refuse:
                    self.connects.append("refused" if self.refuse else "unrelated")
                    writer.write(b"\x05\x02\x00\x01" + bytes(6) if kind == "socks" else
                                 b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
                    await writer.drain()
                    return
                address = V6 if name == V6 else IP
                inbound, upstream = await asyncio.open_connection(address, port)
                if self.closing:
                    return
                known = upstream.get_extra_info("sockname")[:2]
                check(known not in self.routes, "Ambiguous comparison tunnel")
                self.routes[known] = kind
                self.tunnels[ident] = (writer, upstream)
                self.connects.append(kind)
                writer.write(b"\x05\x00\x00\x01" + bytes(6) if kind == "socks" else
                             b"HTTP/1.1 200 Connection Established\r\n\r\n")
                await writer.drain()
            async def pump(source, target):
                while data := await source.read(65536):
                    target.write(data)
                    await target.drain()
            pending = [asyncio.create_task(pump(reader, upstream)), asyncio.create_task(pump(inbound, writer))]
            await asyncio.wait(pending, return_when=asyncio.FIRST_COMPLETED)
        except (asyncio.IncompleteReadError, asyncio.LimitOverrunError, TimeoutError, ConnectionError, ValueError):
            pass
        except Exception as exc:
            self.lab.errors.append(type(exc).__name__)
        finally:
            for task in pending:
                task.cancel()
            if pending:
                await asyncio.gather(*pending, return_exceptions=True)
            writer.close()
            if upstream:
                upstream.close()
            if known:
                self.routes.pop(known, None)
            self.tunnels.pop(ident, None)
