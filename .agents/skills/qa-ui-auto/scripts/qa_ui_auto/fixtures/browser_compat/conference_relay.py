"""A disposable TURN pair for two Chromium peers on the same isolated lab.

Each side has independent credentials and one or more real UDP allocations.
Only the opposite side's currently bound allocation can receive packets.
No SDP, credentials, ICE addresses or packet bodies are kept in evidence.
"""
from __future__ import annotations

import asyncio
from collections import Counter
import secrets
import struct

from .lab_access import IP, TURN
from .package import check
from .rtc_relay import REALM


class Allocation(asyncio.DatagramProtocol):
    def __init__(self, server, source, side):
        self.server, self.source, self.side = server, source, side
        self.channels = {}
        self.permissions = set()

    def connection_made(self, transport):
        self.transport = transport
        self.address = transport.get_extra_info("sockname")[:2]

    def peer(self, target):
        peer = self.server.sockets.get(target)
        check(peer is not None and peer.side != self.side, "Unowned TURN counterpart")
        return peer

    def send(self, target, data):
        peer = self.peer(target)
        check(peer in self.permissions and 0 < len(data) <= 2048, "Invalid TURN permission or size")
        self.transport.sendto(data, peer.address)

    def datagram_received(self, packet, address):
        from aioice import stun
        try:
            peer = self.peer(address)
            check(0 < len(packet) <= 2048, "Invalid TURN datagram")
            # ICE may check one direction before the other grants permission.
            if peer not in self.permissions:
                return
            channel = next((k for k, node in self.channels.items() if node is peer), None)
            if channel:
                outgoing = struct.pack("!HH", channel, len(packet)) + packet
            else:
                outgoing = bytes(stun.Message(stun.Method.DATA, stun.Class.INDICATION,
                                              attributes={"XOR-PEER-ADDRESS": address, "DATA": packet}))
            self.server.transport.sendto(outgoing, self.source)
            self.server.received[self.side] += len(packet)
        except Exception:
            self.server.reject()


class MeetingRelay(asyncio.DatagramProtocol):
    def __init__(self):
        from aioice.turn import make_integrity_key
        self.users = [(secrets.token_hex(12), secrets.token_hex(24)) for _ in range(2)]
        self.keys = {user: (side, make_integrity_key(user, REALM, password))
                     for side, (user, password) in enumerate(self.users)}
        self.nonce = secrets.token_hex(16).encode("ascii")
        self.pending, self.clients, self.sockets = {}, {}, {}
        self.allocated, self.received = Counter(), Counter()
        self.reported = [0, 0]
        self.transport = None
        self.issued = False

    async def start(self, lab):
        check(lab.case.number == 27 and lab.access.secure, "TURN requires the isolated HTTPS meeting")
        self.lab = lab
        self.transport, _ = await asyncio.get_running_loop().create_datagram_endpoint(
            lambda: self, local_addr=(IP, TURN))
        lab.extensions["local-ice"] = self.configuration

    async def configuration(self, request, route):
        from aiohttp import web
        check(not self.issued and request.method == "POST" and request.secure
              and not request.query and not request.content_length and route == "direct"
              and request.headers.get("Origin") == self.lab.access.origin(), "Unexpected TURN request")
        self.issued = True
        return web.json_response([dict(urls=f"turn:{IP}:{TURN}?transport=udp", username=user, credential=password)
                                  for user, password in self.users], headers={"Cache-Control": "no-store"})

    def reject(self):
        self.lab.errors.append("unowned meeting datagram")

    def datagram_received(self, packet, source):
        from aioice import stun
        try:
            check(self.issued and 4 <= len(packet) <= 2304, "Unexpected meeting packet")
            if 0x40 <= packet[0] < 0x80:
                number, size = struct.unpack_from("!HH", packet)
                check(0 <= len(packet) - 4 - size <= 3, "Unexpected TURN channel size")
                client = self.clients[source]
                client.send(client.channels[number].address, packet[4:4 + size])
                return
            msg = stun.parse_message(packet)
            attrs, method = msg.attributes, msg.message_method
            if msg.message_class == stun.Class.INDICATION:
                check(method == stun.Method.SEND, "Unrecognized TURN indication")
                self.clients[source].send(attrs["XOR-PEER-ADDRESS"], attrs["DATA"])
                return
            check(msg.message_class == stun.Class.REQUEST, "Unexpected meeting reply")
            if method == stun.Method.ALLOCATE and "MESSAGE-INTEGRITY" not in attrs:
                self.reply(msg, source, {"ERROR-CODE": (401, "Unauthorized"), "REALM": REALM,
                                         "NONCE": self.nonce}, None)
                return
            side, key = self.keys[attrs["USERNAME"]]
            check(attrs["REALM"] == REALM and attrs["NONCE"] == self.nonce
                  and msg.check_message_integrity(key), "Invalid TURN credentials")
            if method == stun.Method.ALLOCATE:
                check(attrs["REQUESTED-TRANSPORT"] == 17 and
                      (source in self.clients or len(self.clients) + len(self.pending) < 16),
                      "Invalid meeting allocation")
                if source not in self.pending:
                    self.pending[source] = asyncio.create_task(self.allocate(msg, source, side, key))
                return
            node = self.clients[source]
            check(node.side == side, "TURN client changed identity")
            if method == stun.Method.REFRESH:
                lifetime = 600 if attrs["LIFETIME"] else 0
                self.reply(msg, source, {"LIFETIME": lifetime}, key)
                if not lifetime:
                    self.retire(node)
                return
            peer = node.peer(attrs["XOR-PEER-ADDRESS"])
            if method == stun.Method.CHANNEL_BIND:
                number = attrs["CHANNEL-NUMBER"]
                check(0x4000 <= number <= 0x7fff and node.channels.get(number, peer) is peer,
                      "Unexpected TURN channel binding")
                node.channels[number] = peer
            else:
                check(method == stun.Method.CREATE_PERMISSION, "Unexpected meeting operation")
            node.permissions.add(peer)
            self.reply(msg, source, {}, key)
        except Exception:
            self.reject()

    def reply(self, msg, address, attrs, key):
        from aioice import stun
        kind = stun.Class.RESPONSE if key else stun.Class.ERROR
        reply = stun.Message(msg.message_method, kind, msg.transaction_id, attrs)
        if key:
            reply.add_message_integrity(key)
        else:
            reply.add_fingerprint()
        self.transport.sendto(bytes(reply), address)

    async def allocate(self, msg, source, side, key):
        try:
            node = self.clients.get(source)
            if not node:
                _, node = await asyncio.get_running_loop().create_datagram_endpoint(
                    lambda: Allocation(self, source, side), local_addr=(IP, 0))
                self.sockets[node.address] = self.clients[source] = node
                self.allocated[side] += 1
            check(node.side == side, "TURN allocation changed identity")
            self.reply(msg, source, {"LIFETIME": 600, "XOR-RELAYED-ADDRESS": node.address,
                                     "XOR-MAPPED-ADDRESS": source}, key)
        except Exception:
            self.reject()
        finally:
            self.pending.pop(source, None)

    def retire(self, node):
        self.clients.pop(node.source)
        self.sockets.pop(node.address)
        node.transport.close()
        for other in self.clients.values():
            other.permissions.discard(node)
            other.channels = {k: p for k, p in other.channels.items() if p is not node}

    def receipt(self):
        observed = [self.received[k] for k in range(2)]
        delta = [n - old for n, old in zip(observed, self.reported)]
        check(self.issued and all(self.allocated[k] for k in range(2)) and min(delta) > 0,
              "Both signed-in TURN endpoints must receive new bytes")
        self.reported = observed
        return {"allocations": [self.allocated[k] for k in range(2)], "forwardedBytes": delta}

    async def stop(self):
        self.issued = False
        if self.transport:
            self.transport.close()
        if self.pending:
            await asyncio.gather(*self.pending.values())
        for node in list(self.clients.values()):
            self.retire(node)
        self.users.clear()
        self.keys.clear()
        check(not (self.clients or self.sockets or self.pending), "TURN allocation outlived the lab")
