"""Disposable STUN and authenticated TURN endpoints for a single synthetic ICE peer.

A relay can only address the measured peer's fixed local socket, never a target
from signaling or from the network. No allocation survives a comparison.
"""
from __future__ import annotations

import asyncio
from collections import Counter
import secrets
import struct

from .lab_access import IP, RTC, STUN, TURN
from .package import check

PEER = IP, RTC
REALM = "bv3.example.org"


class Relay(asyncio.DatagramProtocol):
    def __init__(self, server, address):
        self.server = server
        self.address = address
        self.channel = None
        self.permitted = False

    def connection_made(self, transport):
        self.transport = transport
        self.local = transport.get_extra_info("sockname")[:2]

    def close(self):
        self.permitted = False
        self.transport.close()

    def datagram_received(self, data, addr):
        from aioice.stun import Message, Class, Method
        if addr != PEER or not self.permitted or not 0 < len(data) <= 2048:
            self.server.reject()
            return
        if self.channel:
            packet = struct.pack("!HH", self.channel, len(data)) + data
        else:
            packet = bytes(Message(Method.DATA, Class.INDICATION,
                                   attributes={"XOR-PEER-ADDRESS": PEER, "DATA": data}))
        self.server.counts["relayedToBrowser"] += 1
        self.server.transport.sendto(packet, self.address)

    def deliver(self, data):
        check(self.permitted and 0 < len(data) <= 2048, "TURN data outside the peer permission")
        self.server.counts["relayedToPeer"] += 1
        self.transport.sendto(data, PEER)


class Server(asyncio.DatagramProtocol):
    def __init__(self, owner, port):
        self.owner = owner
        self.port = port
        self.clients = {}
        self.pending = set()
        self.counts = Counter()
        self.tasks = set()
        self.nonce = secrets.token_hex(16).encode()

    def connection_made(self, transport):
        self.transport = transport

    def reject(self):
        self.counts["unexpected"] += 1
        self.owner.lab.errors.append("unknown controlled datagram")

    def datagram_received(self, packet, address):
        from aioice import stun
        try:
            if packet == self.owner.calibrate:
                self.transport.sendto(packet, address)
                return
            self.counts["received"] += 1
            check(self.owner.current and 4 <= len(packet) <= 2304, "Unexpected datagram")
            if 0x40 <= packet[0] < 0x80:
                channel, size = struct.unpack_from("!HH", packet)
                client = self.clients[address]
                check(channel == client.channel and 0 <= len(packet) - size - 4 <= 3, "Unbound channel")
                client.deliver(packet[4:4+size])
                return
            msg = stun.parse_message(packet)
            attrs = msg.attributes
            if msg.message_class == stun.Class.INDICATION:
                check(msg.message_method == stun.Method.SEND and attrs["XOR-PEER-ADDRESS"] == PEER,
                      "Unowned SEND indication")
                self.clients[address].deliver(attrs["DATA"])
                return
            check(msg.message_class == stun.Class.REQUEST, "Unsolicited reply")
            if msg.message_method == stun.Method.BINDING:
                self.counts["binding"] += 1
                self.reply(msg, address, {"XOR-MAPPED-ADDRESS": address})
                return
            check(self.port == TURN and self.owner.relay, "Unexpected allocation")
            if "MESSAGE-INTEGRITY" not in attrs and msg.message_method == stun.Method.ALLOCATE:
                self.reply(msg, address, {"ERROR-CODE": (401, "Unauthorized"), "REALM": REALM,
                                          "NONCE": self.nonce}, unauthorized=True)
                return
            check(attrs["USERNAME"] == self.owner.user and attrs["REALM"] == REALM and attrs["NONCE"] == self.nonce
                  and msg.check_message_integrity(self.owner.key), "Invalid comparison TURN credentials")
            if msg.message_method == stun.Method.ALLOCATE:
                check(attrs["REQUESTED-TRANSPORT"] == 17 and len(self.clients) + len(self.pending) < 16,
                      "Unexpected TURN allocation")
                if address not in self.pending:
                    self.pending.add(address)
                    task = asyncio.create_task(self.allocate(address, msg))
                    self.tasks.add(task)
                    task.add_done_callback(self.tasks.discard)
                return
            client = self.clients[address]
            if msg.message_method == stun.Method.REFRESH:
                lifetime = 0 if attrs["LIFETIME"] == 0 else 600
                self.reply(msg, address, {"LIFETIME": lifetime}, authenticated=True)
                if not lifetime:
                    client.close()
                    self.clients.pop(address)
                return
            check(attrs["XOR-PEER-ADDRESS"] == PEER, "Unexpected TURN destination")
            if msg.message_method == stun.Method.CHANNEL_BIND:
                channel = attrs["CHANNEL-NUMBER"]
                check(0x4000 <= channel <= 0x7fff, "Invalid comparison channel")
                client.channel = channel
            else:
                check(msg.message_method == stun.Method.CREATE_PERMISSION, "Unexpected TURN operation")
            client.permitted = True
            self.counts["peerPermission"] += 1
            self.reply(msg, address, {}, authenticated=True)
        except Exception:
            self.reject()

    async def allocate(self, address, msg):
        try:
            client = self.clients.get(address)
            if not client:
                _, client = await asyncio.get_running_loop().create_datagram_endpoint(
                    lambda: Relay(self, address), local_addr=(IP, 0))
                self.clients[address] = client
                self.counts["allocation"] += 1
            self.reply(msg, address, {"LIFETIME": 600, "XOR-RELAYED-ADDRESS": client.local,
                                      "XOR-MAPPED-ADDRESS": address}, authenticated=True)
        except Exception:
            self.reject()
        finally:
            self.pending.discard(address)

    def reply(self, msg, address, fields, *, unauthorized=False, authenticated=False):
        from aioice import stun
        kind = stun.Class.ERROR if unauthorized else stun.Class.RESPONSE
        response = stun.Message(msg.message_method, kind, msg.transaction_id, fields)
        if authenticated:
            response.add_message_integrity(self.owner.key)
        else:
            response.add_fingerprint()
        self.transport.sendto(bytes(response), address)

    async def clear(self):
        if self.tasks:
            await asyncio.gather(*self.tasks)
        for client in self.clients.values():
            client.close()
        self.clients.clear()
        self.counts.clear()


async def start(owner):
    import socket
    servers = {}
    loop = asyncio.get_running_loop()
    try:
        for port in (STUN, TURN):
            _, server = await loop.create_datagram_endpoint(lambda: Server(owner, port), local_addr=(IP, port))
            servers[port] = server
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
                probe.setblocking(False)
                probe.connect((IP, port))
                await loop.sock_sendall(probe, owner.calibrate)
                reply = await asyncio.wait_for(loop.sock_recv(probe, 100), 2)
                check(reply == owner.calibrate, "Missing STUN or TURN receiver control")
        return servers
    except BaseException:
        for server in servers.values():
            server.transport.close()
        raise
