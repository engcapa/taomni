"""Ephemeral local relay authentication and one fixed WebSocket exchange."""
from __future__ import annotations

import base64
import secrets
from threading import Lock


def request(peer):
    data = bytearray()
    while b"\r\n\r\n" not in data:
        chunk = peer.recv(4096)
        if not chunk:
            raise EOFError
        data.extend(chunk)
        if len(data) > 16384:
            raise EOFError
    lines = bytes(data).split(b"\r\n\r\n", 1)[0].split(b"\r\n")
    auth = []
    for header in lines[1:]:
        key, sep, value = header.partition(b":")
        if not sep or key.strip() != key or key.lower() == b"authorization":
            raise ValueError("unexpected authorization or malformed HTTP field")
        if key.lower() == b"proxy-authorization":
            auth.append(value.strip())
    return lines[0], auth


class LocalChallenge:
    def __init__(self):
        self.ticket = secrets.token_hex(48).encode("ascii")
        self.realm = b"taomni-browser-" + self.ticket[:32]
        self.expected = b"Basic " + base64.b64encode(self.ticket[32:64] + b":" + self.ticket[64:])
        self.lock = Lock()

    def accepts(self, peer, supplied, events):
        with self.lock:
            if not supplied:
                events.append("proxy-challenge")
                peer.sendall(b'HTTP/1.1 407 Proxy Authentication Required\r\n'
                             b'Proxy-Authenticate: Basic realm="' + self.realm + b'"\r\n'
                             b'Content-Length: 0\r\nConnection: close\r\n\r\n')
                return False
            if len(supplied) != 1 or not secrets.compare_digest(supplied[0], self.expected):
                events.append("unexpected-auth")
                return False
            events.append("proxy-authenticated")
            return True


def document(peer, ws_host, ws_port):
    # A valid frame requires both the disabled APIs and an actual round trip.
    # The proxy-only name has no local resolution. The relay connects only to
    # the supervisor's preassigned loopback port.
    origin = f"ws://{ws_host}:{ws_port}".encode("ascii")
    html = (b'<!doctype html><meta charset=utf-8><title>Taomni QA</title>'
            b'<style>html{background:#ffffff}</style><script>'
            b'const blocked=["RTCPeerConnection","webkitRTCPeerConnection","RTCIceTransport",'
            b'"RTCDtlsTransport","RTCSctpTransport","WebTransport"];'
            b'const echo=new WebSocket("' + origin + b'/verified");'
            b'echo.onopen=()=>echo.send(blocked.every(k=>typeof window[k]==="undefined")'
            b'?"rtc-disabled":"rtc-exposed");'
            b'echo.onmessage=e=>{if(e.data==="verified"){'
            b'document.documentElement.style.backgroundColor="#153953";echo.close();}};'
            b'</script>')
    peer.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n"
                 b"Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; "
                 b"script-src 'unsafe-inline'; connect-src " + origin + b"\r\n"
                 b"Connection: close\r\nContent-Length: " + str(len(html)).encode() + b"\r\n\r\n" + html)


def echo(peer, host, port, http, events):
    from wsproto import WSConnection, ConnectionType
    from wsproto.events import Request, AcceptConnection, TextMessage, CloseConnection

    connection = WSConnection(ConnectionType.SERVER)
    accepted = answered = False
    try:
        for _ in range(16):
            data = peer.recv(4096)
            if not data:
                break
            connection.receive_data(data)
            for event in connection.events():
                if isinstance(event, Request) and not accepted:
                    origins = [v for k, v in event.extra_headers if k.lower() == b"origin"]
                    if (event.host != f"{host}:{port}" or event.target != "/verified"
                            or origins != [f"http://127.0.0.1:{http}".encode("ascii")]
                            or any(k.lower() in {b"authorization", b"proxy-authorization"}
                                   for k, _ in event.extra_headers)):
                        events.append("unexpected-upgrade")
                        return
                    peer.sendall(connection.send(AcceptConnection()))
                    accepted = True
                elif isinstance(event, TextMessage) and accepted and not answered:
                    if event.data != "rtc-disabled" or not event.message_finished:
                        events.append("unexpected-rtc")
                        return
                    events.append("ws-rtc-disabled")
                    peer.sendall(connection.send(TextMessage(data="verified")))
                    answered = True
                elif isinstance(event, CloseConnection) and answered:
                    peer.sendall(connection.send(event.response()))
                    return
                else:
                    events.append("unexpected-ws-frame")
                    return
    except (OSError, ValueError):
        if answered:
            return
    events.append("unexpected-ws")
