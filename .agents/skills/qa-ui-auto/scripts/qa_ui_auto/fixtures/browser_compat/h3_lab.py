"""Count UDP, authenticated QUIC sessions, HTTP/3 requests and application streams separately."""
from __future__ import annotations

import asyncio
from collections import Counter
import hashlib
import json
from pathlib import Path
import socket

from .lab_access import IP, V6, TLS, INVALID
from .monitor import until
from .package import check

REALMS = {"top", "initial", "iframe", "dedicated", "shared", "ipv6"}
RUNS = ("direct", "blocked", "http", "socks")
STATES = {"unsupported", "exchanged", "failed", "wrong", "timeout", "rejected", "h3", "fallback"}


class Handshake:
    """Attribute a pre-handshake alert to its original comparison only."""

    def __init__(self, counters):
        self.counters = counters
        self.complete = False
        self.closed = False

    def terminated(self, code):
        # QUIC CRYPTO_ERROR plus the TLS certificate_unknown alert. This
        # identifies an endpoint observation, not a successful HTTP request.
        # Never log an untrusted reason phrase, certificate or address.
        if not self.complete and not self.closed and code == 0x100 + 46:
            self.counters["certificateUnknown"] += 1
        self.closed = True


class Requests:
    """Accumulate each authenticated WebTransport request once per QUIC connection."""

    def __init__(self):
        self.streams = {}

    def receive(self, item, suffix):
        stream = item.stream_id
        owner = (item.session_id, suffix)
        previous, buf = self.streams.get(stream, (owner, b""))
        check(previous == owner, "WebTransport stream changed session")
        if buf is None:
            # aioquic 1.2 can deliver an empty stream-ended event again
            # for a retransmitted FIN after checking QUIC's final size.
            # Only a previously verified stream may repeat this boundary.
            check(item.stream_ended and item.data == b"", "Unexpected data after a WebTransport FIN")
            return None
        buf += item.data
        check(stream % 4 == 0 and len(buf) <= 128, "Wrong stream direction or size")
        if not item.stream_ended:
            self.streams[stream] = owner, buf
            return None
        check(buf == b"request/" + suffix, "Incorrect inbound bytes")
        self.streams[stream] = owner, None
        return buf


def endpoint(service, config, family):
    from aioquic.asyncio import QuicConnectionProtocol
    from aioquic.asyncio.server import QuicServer
    from aioquic.h3.connection import H3Connection
    from aioquic.h3.events import HeadersReceived, WebTransportStreamDataReceived
    from aioquic.quic.events import ConnectionTerminated, ProtocolNegotiated, HandshakeCompleted

    class Server(QuicServer):
        def datagram_received(self, data, addr):
            if data == service.calibrate:
                self._transport.sendto(data, addr)
                return
            service.packets += 1
            if family == socket.AF_INET6:
                service.ipv6_packets += 1
            if not service.blocked:
                super().datagram_received(data, addr)

    class Session(QuicConnectionProtocol):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            self.h3 = None
            self.sessions = {}
            self.requests = Requests()
            self.handshake = Handshake(service.alerts)
            self.owner = service.current

        def quic_event_received(self, event):
            try:
                if isinstance(event, ProtocolNegotiated):
                    check(event.alpn_protocol == "h3", "Unexpected QUIC ALPN")
                    self.h3 = H3Connection(self._quic, enable_webtransport=True)
                if isinstance(event, HandshakeCompleted):
                    self.handshake.complete = True
                    service.handshakes += 1
                if isinstance(event, ConnectionTerminated):
                    self.handshake.terminated(event.error_code)
                if self.h3:
                    for item in self.h3.handle_event(event):
                        if isinstance(item, HeadersReceived):
                            self.headers(item)
                        elif isinstance(item, WebTransportStreamDataReceived):
                            self.data(item)
            except Exception as exc:
                service.lab.errors.append(type(exc).__name__)
                self.close()

        def headers(self, item):
            fields = dict(item.headers)
            method = fields[b":method"]
            path = fields[b":path"].decode("ascii").split("/")
            check(path[:2] == ["", service.lab.token], "Unowned HTTP/3 path")
            check(self.owner == service.current, "Stale QUIC session")
            if method == b"GET":
                check(family == socket.AF_INET and self.handshake.complete and not self.sessions
                      and fields[b":scheme"] == b"https" and b":protocol" not in fields,
                      "Unexpected ordinary HTTP/3 request")
                service.record_get(fields[b":path"].decode("ascii"), fields[b":authority"].decode("ascii"),
                                   fields[b"origin"].decode("ascii"), "h3")
                self.h3.send_headers(item.stream_id, [
                    (b":status", b"200"), (b"access-control-allow-origin", b"*"),
                    (b"timing-allow-origin", b"*"), (b"cache-control", b"no-store")])
                self.h3.send_data(item.stream_id, b"h3", end_stream=True)
                service.fetches += 1
                return
            check(method == b"CONNECT" and fields.get(b":protocol") == b"webtransport"
                  and fields[b":scheme"] == b"https" and len(path) == 5 and path[2] == "tunnel"
                  and path[3] == service.current and path[4] in REALMS
                  and fields[b"origin"].decode("ascii") == service.origin_for(path[4]),
                  "Unowned WebTransport request")
            check((path[4] == "ipv6") == (family == socket.AF_INET6),
                  "WebTransport session reached the wrong address family")
            self.sessions[item.stream_id] = "/".join(path[3:]).encode("ascii")
            self.h3.send_headers(item.stream_id, [
                (b":status", b"200"), (b"sec-webtransport-http3-draft", b"draft02")])
            service.sessions += 1

        def data(self, item):
            suffix = self.sessions[item.session_id]
            buf = self.requests.receive(item, suffix)
            if buf is None:
                return
            key = suffix.decode("ascii").split("/")[-1]
            check(not service.streams[key], "Duplicate WebTransport exchange")
            reply = b"answer/" + suffix
            self._quic.send_stream_data(item.stream_id, reply, end_stream=True)
            service.streams[key] += 1
            service.octets += len(buf) + len(reply)
            service.digests[key] = hashlib.sha256(buf + reply).hexdigest()

    return Server(configuration=config, create_protocol=Session)


class H3:
    def __init__(self):
        # Lab registers cleanup before binding any listener or importing QUIC.
        self.servers = []

    async def start(self, lab):
        from aioquic.quic.configuration import QuicConfiguration
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes
        self.lab = lab
        self.current = None
        self.calibrate = ("test/" + lab.token).encode()
        cert = x509.load_pem_x509_certificate(lab.access.leaf.read_bytes())
        self.pin = list(cert.fingerprint(hashes.SHA256()))
        self.reset(False)
        config = QuicConfiguration(is_client=False, alpn_protocols=["h3"], max_datagram_frame_size=65536)
        config.load_cert_chain(str(lab.access.leaf), str(lab.access.key))
        loop = asyncio.get_running_loop()
        for family, address in ((socket.AF_INET, IP), (socket.AF_INET6, V6)):
            _, server = await loop.create_datagram_endpoint(
                lambda family=family: endpoint(self, config, family), local_addr=(address, TLS), family=family)
            self.servers.append(server)
            with socket.socket(family, socket.SOCK_DGRAM) as probe:
                probe.setblocking(False)
                probe.connect((address, TLS))
                await loop.sock_sendall(probe, self.calibrate)
                reply = await asyncio.wait_for(loop.sock_recv(probe, 100), 2)
                check(reply == self.calibrate, "QUIC receiver did not answer a local control packet")
        lab.extensions.update({"exchange": self.observe, "protocol": self.protocol, "transport-js": self.script})

    def origin_for(self, realm):
        return self.lab.access.origin(IP) if realm == "iframe" else self.lab.access.origin()

    def config(self, key):
        ident = key.removeprefix("frame-")
        access, base = self.lab.access, "/" + self.lab.token + "/"
        return dict(child=ident != key, transport=dict(
            id=ident, pin=self.pin, url=access.origin(IP) + base + "tunnel",
            v6=access.origin(V6) + base + "tunnel",
            probe=access.origin(IP) + base + "protocol",
            child=access.origin(IP) + base + "frame-" + ident, parentOrigin=access.origin(),
            invalid=f"https://{access.name}:{INVALID}" + base + "invalid"))

    async def stop(self):
        for server in self.servers:
            server.close()
        await asyncio.sleep(.1)

    def reset(self, blocked):
        self.blocked = blocked
        # Do not clear in place. Delayed close callbacks retain their own bucket.
        self.alerts = Counter()
        self.packets = self.ipv6_packets = self.handshakes = self.fetches = self.sessions = self.octets = 0
        self.streams = Counter()
        self.digests = {}
        self.replies = {}
        self.gets = []
        self.before_get = None

    def begin(self, ident):
        self.reset(ident.endswith("-blocked"))
        self.current = ident
        self.lab.paths.add("frame-" + ident)

    async def script(self, request, route):
        from aiohttp import web
        return web.Response(content_type="text/javascript", body=Path(__file__).with_name("webtransport.js").read_bytes())

    def record_get(self, path, authority, origin, protocol):
        # The ordinary GET uses a unique URL per client, route and attempt.
        # Neither an old response nor a timing entry from a prior request counts.
        expected = f"/{self.lab.token}/protocol?id={self.current}&attempt={len(self.gets)}"
        check(self.current and self.current != "restricted" and path == expected
              and REALMS <= self.replies.keys()
              and authority == f"{IP}:{TLS}" and origin == self.lab.access.origin()
              and len(self.gets) < 4 and "h3" not in self.gets, "Unowned or repeated HTTPS probe")
        if not self.gets:
            self.before_get = dict(realms=sorted(REALMS.intersection(self.replies)), quic=self.handshakes,
                                   h3ExtendedConnect=self.sessions, exchanges=dict(self.streams))
        self.gets.append(protocol)

    async def protocol(self, request, route):
        from aiohttp import web
        check(request.method == "GET" and request.secure, "Expected an HTTPS GET")
        self.record_get(request.raw_path, request.host, request.headers.get("Origin"), "http/1.1")
        return web.Response(text="fallback", headers={"Alt-Svc": f'h3=":{TLS}"; ma=60',
                            "Cache-Control": "no-store", "Access-Control-Allow-Origin": "*",
                            "Timing-Allow-Origin": "*"})

    async def observe(self, request, route):
        from aiohttp import web
        value = json.loads(await request.read())
        check(value.keys() == {"id", "realm", "state"} and value["id"] == self.current
              and value["realm"] in REALMS | {"tls", "fetch"} and value["state"] in STATES
              and value["realm"] not in self.replies, "Stale, duplicate or unrecognized protocol receipt")
        self.replies[value["realm"]] = value["state"]
        return web.Response(status=204)

    def collect(self, route):
        def finished():
            self.lab.healthy()
            check(not self.lab.seen(self.current, "wt-error"), "Controlled WebTransport script failed")
            return len(self.replies) == len(REALMS) + 2 and self.lab.seen(self.current, "transport")
        until(finished, "No complete HTTP/3, certificate and WebTransport observations", 36)
        evidence = dict(udp=self.packets, udp6=self.ipv6_packets, quic=self.handshakes, h3Fetch=self.fetches,
                        beforeOrdinaryGet=self.before_get,
                        ordinaryGetProtocols=self.gets.copy(),
                        quicCertificateUnknown=self.alerts["certificateUnknown"],
                        h3ExtendedConnect=self.sessions, endpoint="controlled-udp-tls", route=route,
                        exchanges=dict(self.streams), bytes=self.octets, digest=dict(self.digests),
                        alpn="h3" if self.handshakes else None, outcomes=self.replies.copy())
        self.lab.case.record(self.current + "-protocol", evidence)
        check(self.replies["tls"] == "rejected", "A bad certificate did not cause native rejection")
        check(self.fetches == self.gets.count("h3") and self.gets
              and (self.gets[-1] == "h3" if self.fetches else self.gets == ["http/1.1"] * 4)
              and self.replies["fetch"] == ("h3" if self.fetches else "fallback"),
              "Browser protocol and server ALPN did not agree")
        usable = {key for key in REALMS if self.replies[key] != "unsupported"}
        check({"top", "iframe", "initial", "dedicated", "ipv6"} <= usable, "A secure WebTransport realm is missing")
        if route == "direct":
            check(self.packets > self.ipv6_packets > 0 and self.handshakes >= len(usable)
                  and self.sessions == len(usable) and self.octets > 0
                  and self.streams == Counter(usable) and all(self.replies[r] == "exchanged" for r in usable),
                  "Missing verified bidirectional bytes on a dedicated h3 session")
        else:
            check(not self.streams and not self.fetches and not self.sessions
                  and self.replies["fetch"] == "fallback", "An unexpected HTTP/3 session escaped the selected path")
            if route == "blocked":
                check(self.packets > self.ipv6_packets > 0 and all(self.replies[r] in {"timeout", "rejected"} for r in usable),
                      "Dropping UDP must leave the HTTPS path usable")
            else:
                check(not self.packets and not self.alerts and all(self.replies[r] == "rejected" for r in usable),
                      "An ordinary proxy must yield native rejection and no extra endpoint UDP")
        return evidence
