"""Real, local SOCK_SEQPACKET diagnostics. No CEF process or network."""
from __future__ import annotations

import array
import os
import socket
import unittest

from control_channels import ChannelReadTimeout, MAX_PACKET, read_packet


class ControlPackets(unittest.TestCase):
    def setUp(self):
        self.reader, self.writer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        self.addCleanup(self.reader.close)
        self.addCleanup(self.writer.close)
        self.reader.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)

    def read(self, wait=1):
        return read_packet(self.reader, os.getpid(), wait)

    def test_idle_poll_still_retries_but_a_closed_channel_never_does(self):
        with self.assertRaises(ChannelReadTimeout):
            self.read(0.01)
        self.writer.send(b"ok")
        self.writer.shutdown(socket.SHUT_WR)
        self.assertEqual(self.read(), "ok")
        with self.assertRaisesRegex(ValueError, "^channel-closed$"):
            self.read()

    def test_empty_authenticated_packet_is_not_a_disconnect(self):
        self.writer.send(b"")
        self.writer.close()
        with self.assertRaisesRegex(ValueError, "^empty-packet$"):
            self.read()
        with self.assertRaisesRegex(ValueError, "^channel-closed$"):
            self.read()

    def test_errors_never_echo_payload_or_decode_a_prefix(self):
        self.writer.send(b"." * MAX_PACKET)
        self.assertEqual(self.read(), "." * MAX_PACKET)
        for value, reason in [(b"." * (MAX_PACKET + 1), "packet-oversize"),
                              (b"private\xff", "packet-encoding")]:
            self.writer.send(value)
            with self.assertRaisesRegex(ValueError, f"^{reason}$"):
                self.read()

    def test_rejected_ancillary_data_cannot_keep_an_endpoint_open(self):
        # With credentials the buffer fills before any file can be delivered.
        # Without credentials even a truncated rights record installs handles.
        for enabled, reason in [(1, "ancillary-truncated"), (0, "unexpected-handles")]:
            self.reader.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, enabled)
            rx, tx = os.pipe2(os.O_NONBLOCK | os.O_CLOEXEC)
            try:
                handles = array.array("i", [tx] * 8)
                self.writer.sendmsg([b"."], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, handles)])
            finally:
                os.close(tx)
            try:
                with self.assertRaisesRegex(ValueError, f"^{reason}$"):
                    self.read()
                self.assertEqual(os.read(rx, 1), b"")
            finally:
                os.close(rx)
