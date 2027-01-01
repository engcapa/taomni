"""The second end of a real ICE, DTLS, SCTP and data-channel session."""
from __future__ import annotations

import asyncio
from collections import Counter
import hashlib
import json
from pathlib import Path
import secrets
import time

from . import rtc_relay
from .lab_access import IP, RTC, STUN, TURN
from .monitor import until
from .package import check

TYPES = {"host", "srflx", "relay", "prflx"}
RUNS = ("direct", "direct-relay", "http", "http-relay", "socks", "socks-relay")


def offer_only(value):
    # Never have the synthetic peer connect to arbitrary remote candidates.
    # Respond to the browser's authenticated ICE checks on one local socket.
    lines = value.splitlines()
    check(len(value) <= 65536 and len([k for k in lines if k.startswith("m=")]) == 1
          and any(k.startswith("m=application ") for k in lines), "Unexpected RTC session media")
    candidates = [k.split() for k in lines if k.startswith("a=candidate:")]
    result = Counter()
    for candidate in candidates:
        check(len(candidate) >= 8 and candidate[6] == "typ" and candidate[7] in TYPES, "Unknown ICE candidate")
        result[candidate[7]] += 1
    safe = [line for line in lines if not line.startswith(("a=candidate:", "a=end-of-candidates"))]
    return "\r\n".join(safe) + "\r\n", dict(result)


async def bind(server, connection, component, addresses, timeout=5):
    from aioice.ice import Candidate, candidate_foundation, candidate_priority, StunProtocol
    check(component == 1 and not connection._protocols, "Unexpected local ICE component")

    class Receiver(StunProtocol):
        def datagram_received(self, data, addr):
            # Count exactly what reached the selected address. No packet
            # bodies or connection identifiers are written to the report.
            if len(data) >= 20 and data[4:8] == b"\x21\x12\xa4\x42" and not data[0] & 0xc0:
                server.traffic["ice"] += 1
            elif len(data) >= 13 and 20 <= data[0] <= 25 and data[1:3] in (b"\xfe\xfd", b"\xfe\xff"):
                server.traffic["dtls"] += 1
            else:
                server.traffic["unexpected"] += 1
                return
            super().datagram_received(data, addr)

    _, protocol = await asyncio.get_running_loop().create_datagram_endpoint(
        lambda: Receiver(connection), local_addr=rtc_relay.PEER)
    protocol.local_candidate = Candidate(
        foundation=candidate_foundation("host", "udp", IP), component=1, transport="udp",
        priority=candidate_priority(component, "host"), host=IP, port=RTC, type="host")
    connection._protocols.append(protocol)
    return [protocol.local_candidate]


class Rtc:
    async def start(self, lab):
        self.lab = lab
        self.peer = None
        self.current = None
        self.calibrate = ("rtc/" + lab.token).encode()
        self.servers = await rtc_relay.start(self)
        lab.extensions.update({"transport-js": self.script, "offer": self.offer, "pair": self.observe})
        self.used = set()

    async def clear(self):
        if self.peer:
            await self.peer.close()
            self.peer = None
        for server in self.servers.values():
            await server.clear()
        self.current = None

    async def stop(self):
        if not hasattr(self, "servers"):
            return
        await self.clear()
        for server in self.servers.values():
            server.transport.close()

    def begin(self, ident):
        from aioice.turn import make_integrity_key
        check(not self.current and ident not in self.used, "Attempt to reuse a prior ICE session")
        self.used.add(ident)
        self.current = ident
        self.relay = ident.endswith("-relay")
        self.user = secrets.token_hex(10)
        self.password = secrets.token_hex(16)
        self.key = make_integrity_key(self.user, rtc_relay.REALM, self.password)
        self.traffic = Counter()
        self.pair = self.channel = self.digest = None
        self.pulses = 0

    def config(self, key):
        if key != self.current:
            return {}
        return dict(rtc=dict(id=key, stun=f"stun:{IP}:{STUN}", turn=f"turn:{IP}:{TURN}?transport=udp",
                             user=self.user, password=self.password, host=IP, port=RTC, relay=self.relay))

    async def script(self, request, route):
        from aiohttp import web
        return web.Response(content_type="text/javascript", body=Path(__file__).with_name("rtc_lab.js").read_bytes())

    async def offer(self, request, route):
        from aiohttp import web
        from aiortc import RTCConfiguration, RTCPeerConnection, RTCSessionDescription
        value = json.loads(await request.read())
        check(not self.peer and self.current and value.keys() == {"id", "sdp"} and value["id"] == self.current,
              "Duplicate or unowned RTC offer")
        remote, self.candidates = offer_only(value["sdp"])
        self.peer = RTCPeerConnection(RTCConfiguration(iceServers=[]))
        self.peer.on("datachannel", self.opened)
        await self.peer.setRemoteDescription(RTCSessionDescription(sdp=remote, type="offer"))
        self.connection = self.peer.sctp.transport.transport.iceGatherer._connection
        self.connection.get_component_candidates = lambda **args: bind(self, self.connection, **args)
        await self.peer.setLocalDescription(await self.peer.createAnswer())
        local = self.peer.localDescription.sdp
        addresses = [k.split()[4:6] for k in local.splitlines() if k.startswith("a=candidate:")]
        check(addresses == [[IP, str(RTC)]], "Unexpected answer address")
        return web.Response(text=local, headers={"Cache-Control": "no-store"})

    def opened(self, channel):
        if self.channel or channel.label != "comparison" or not self.current:
            self.lab.errors.append("unexpected channel")
            return
        self.channel = channel
        channel.on("message", self.received)

    def received(self, message):
        if not self.digest and message == "request/" + self.current:
            reply = "answer/" + self.current
            self.digest = hashlib.sha256((message + reply).encode()).hexdigest()
            self.channel.send(reply)
        elif self.digest and message == f"still/{self.current}/{self.pulses + 1}":
            self.pulses += 1
        else:
            self.lab.errors.append("stale or incorrect channel bytes")

    async def observe(self, request, route):
        from aiohttp import web
        value = json.loads(await request.read())
        check(value.keys() == {"id", "local", "remote", "relayProtocol"} and self.digest and not self.pair
              and value.pop("id") == self.current and value["remote"] == "host" and value["local"] in TYPES
              and value["relayProtocol"] == ("udp" if self.relay else None), "Invalid selected pair")
        self.pair = value
        return web.Response(status=204)

    def collect(self, route):
        def finished():
            self.lab.healthy()
            check(not self.lab.seen(self.current, "rtc-failure"), "The native data channel failed")
            return self.pair and self.pulses >= 3 and self.lab.seen(self.current, "rtc")
        until(finished, "Missing authenticated data channel application bytes", 40)
        check(self.peer.connectionState == "connected" and self.channel.readyState == "open"
              and self.traffic["ice"] > 0 and self.traffic["dtls"] > 0 and not self.traffic["unexpected"],
              "Channel or controlled ICE and DTLS evidence is missing")
        selected = self.connection._nominated[1]
        check(selected.local_addr == rtc_relay.PEER and selected.nominated, "Incorrect native peer socket")
        turn = self.servers[TURN]
        matched = sum(client.local == selected.remote_addr for client in turn.clients.values())
        if self.relay:
            check(matched == 1 and all(turn.counts[k] > 0 for k in (
                "allocation", "peerPermission", "relayedToPeer", "relayedToBrowser"))
                and self.pair["local"] == "relay" and self.candidates.get("relay", 0) > 0,
                "A relay-only exchange did not traverse the owned TURN allocation")
        else:
            check(not matched and not turn.counts and self.servers[STUN].counts["binding"] > 0
                  and self.pair["local"] != "relay", "The selected pair did not use the expected direct RTC peer")
        proof = dict(route=route, pair=self.pair, candidates=self.candidates, digest=self.digest,
                     reach="controlled-turn" if matched else "controlled-peer", signals=self.pulses,
                     packets=dict(self.traffic), stun=dict(self.servers[STUN].counts), turn=dict(turn.counts))
        self.lab.case.record(self.current + "-rtc", proof)
        return proof

    def quiet(self):
        original = self.pulses
        time.sleep(1.5)
        check(original >= 3 and self.pulses == original and not self.traffic["unexpected"],
              "A stale data channel kept delivering application bytes or received unknown traffic")
        self.lab.healthy()
        self.lab.perform(self.clear())
        return {"closedPeer": True, "staleMessages": 0}
