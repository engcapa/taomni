"""Short-lived, loopback-only origins. Never read or write a TLS private key."""
from __future__ import annotations

import base64
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from hashlib import sha256
import ipaddress
import select
import socket
import socketserver
import threading
import time

from candidate import require
from package_qa import guarded_cleanup


def server_context():
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from OpenSSL import SSL

    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "localhost")])
    now = datetime.now(timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
            .public_key(key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - timedelta(minutes=1)).not_valid_after(now + timedelta(minutes=10))
            .add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
            .add_extension(x509.KeyUsage(True, False, False, False, False, False, False, False, False),
                           critical=True)
            .add_extension(x509.ExtendedKeyUsage([x509.ExtendedKeyUsageOID.SERVER_AUTH]), critical=True)
            .add_extension(x509.SubjectAlternativeName([
                x509.DNSName("localhost"), x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]),
                critical=False).sign(key, hashes.SHA256()))
    context = SSL.Context(SSL.TLS_SERVER_METHOD)
    context.set_min_proto_version(SSL.TLS1_2_VERSION)
    context.use_certificate(cert)
    context.use_privatekey(key)
    context.check_privatekey()
    return context, cert.public_bytes(serialization.Encoding.DER)


@contextmanager
def isolated_tls(record: dict):
    """The supervisor cannot modify trust. Only exchange a public leaf and its pin."""
    context, public = server_context()
    pin = sha256(public).hexdigest().upper()
    record["tls"] = {"certificateSha256": pin, "restored": False}

    def restore():
        print("CHECK-HTTPS-RESTORATION", pin, flush=True)
        require(input() == "RESTORED-HTTPS " + pin, "missing HTTPS trust restoration")
        record["tls"]["restored"] = True

    with guarded_cleanup("HTTPS test and trust restoration failed", restore):
        print("CHECK-HTTPS-TRUST", pin, base64.b64encode(public).decode("ascii"), flush=True)
        require(input() == "READY-HTTPS " + pin, "missing HTTPS test authorization")
        yield context


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = False
    allow_reuse_address = False

    def __init__(self, handler):
        self.handler = handler
        super().__init__(("127.0.0.1", 0), Request)
        self.port = self.server_address[1]
        self.worker = threading.Thread(target=self.serve_forever, args=(0.05,))
        self.worker.start()

    def close(self):
        self.shutdown()
        self.worker.join()
        self.server_close()


class Request(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(3)
        try:
            self.server.handler(self.request)
        except (OSError, EOFError):
            # Chromium may close speculative connections before sending a request.
            pass


def headers(peer):
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = peer.recv(4096)
        if not chunk:
            raise EOFError
        data += chunk
        if len(data) > 16384:
            raise EOFError
    return data.split(b"\r\n", 1)[0]


def respond(peer, color: str):
    html = ('<!doctype html><meta charset=utf-8><title>Taomni QA</title>'
            '<style>html{background:#' + color + '}</style>').encode()
    peer.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n"
                 b"Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n"
                 b"Connection: close\r\nContent-Length: " + str(len(html)).encode() + b"\r\n\r\n" + html)


def blocked_target(line):
    """Describe rejected requests without storing hostnames, paths, headers or payloads."""
    from urllib.parse import urlsplit

    try:
        method, destination, version = line.split(b" ")
        if method not in {b"CONNECT", b"GET", b"POST", b"HEAD"} or version != b"HTTP/1.1":
            return "invalid-method"
        target = urlsplit((b"//" if method == b"CONNECT" else b"") + destination)
        host = (target.hostname or b"").lower()
        if not host or target.username is not None or target.password is not None:
            return "invalid-target"
        category = {
            b"127.0.0.1": "loopback", b"localhost": "loopback", b"::1": "loopback",
            b"taomni-dns.invalid": "dns-control",
            b"www.google.com": "search", b"connectivitycheck.gstatic.com": "connectivity",
        }.get(host, "other")
        port = target.port or 80
        return f"{method.decode('ascii')}-{category}-{port}"
    except (UnicodeError, ValueError):
        return "invalid-target"


class Origins:
    def __init__(self, resources, record, relay):
        self.events = record["origins"] = []
        self.denied = record["blockedDestinations"] = []
        self.relay = relay
        self.secure = resources.enter_context(isolated_tls(record)) if relay else None
        self.rejected, _ = server_context()

        def listen(handler):
            server = Server(handler)
            resources.callback(server.close)
            return server.port

        self.http = listen(self.plain)
        self.tls = listen(lambda sock: self.handshake(sock, True))
        self.reject = listen(lambda sock: self.handshake(sock, False))
        self.proxy = listen(self.forward) if relay else 0

    def environment(self):
        ports = {"HTTP": self.http, "TLS": self.tls, "REJECT": self.reject, "RELAY": self.proxy}
        return {"TAOMNI_CEF_QA_" + key: str(port) for key, port in ports.items() if port}

    def plain(self, peer):
        line = headers(peer)
        if line != b"GET /plain HTTP/1.1":
            self.events.append("unexpected-http")
            return
        self.events.append("http")
        respond(peer, "153953")

    def handshake(self, peer, trusted):
        from OpenSSL import SSL
        context = self.secure if trusted else self.rejected
        if not context:
            self.events.append("unexpected-tls")
            return
        # Use an OS receive timeout for blocking TLS and a bounded request.
        peer.setblocking(True)
        for option in (socket.SO_RCVTIMEO, socket.SO_SNDTIMEO):
            peer.setsockopt(socket.SOL_SOCKET, option, 3000)
        tls = SSL.Connection(context, peer)
        tls.set_accept_state()
        try:
            tls.do_handshake()
            line = headers(tls)
            if not trusted or line != b"GET /secure HTTP/1.1":
                self.events.append("unexpected-https")
                return
            self.events.append("https")
            respond(tls, "304334")
            tls.shutdown()
        except (SSL.Error, EOFError, OSError):
            if not trusted:
                self.events.append("rejected-handshake")

    def forward(self, peer):
        # Closed vocabulary. Never resolve a name or connect to a destination
        # supplied by the client, including for CONNECT.
        line = headers(peer)
        address = f"http://127.0.0.1:{self.http}"
        if line == f"GET {address}/closed HTTP/1.1".encode():
            self.events.append("proxy-refused")
            return
        if line == f"GET {address}/plain HTTP/1.1".encode():
            self.events.append("proxy-http")
            with socket.create_connection(("127.0.0.1", self.http), timeout=3) as remote:
                remote.sendall(b"GET /plain HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
                while data := remote.recv(4096):
                    peer.sendall(data)
            return
        if line == f"CONNECT localhost:{self.tls} HTTP/1.1".encode():
            port, label = self.tls, "proxy-tls"
        elif line == f"CONNECT 127.0.0.1:{self.reject} HTTP/1.1".encode():
            port, label = self.reject, "proxy-reject"
        else:
            if len(self.denied) < 32:
                self.denied.append(blocked_target(line))
            self.events.append("unexpected-proxy")
            return
        self.events.append(label)
        with socket.create_connection(("127.0.0.1", port), timeout=3) as remote:
            peer.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            deadline = time.monotonic() + 4
            while time.monotonic() < deadline:
                for source in select.select([remote, peer], [], [], 0.1)[0]:
                    data = source.recv(16384)
                    if not data:
                        return
                    (peer if source is remote else remote).sendall(data)
