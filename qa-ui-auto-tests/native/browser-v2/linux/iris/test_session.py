"""No CEF, display or user profile is needed for these Linux IPC controls."""
import os
import socket
import unittest
from unittest.mock import patch

import matrix
from matrix import iris_session as link


class SessionTest(unittest.TestCase):
    def setUp(self):
        self.owner, self.entry = socket.socketpair(type=socket.SOCK_SEQPACKET)
        for end in (self.owner, self.entry):
            self.addCleanup(end.close)
            end.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        self.first = "a" * 32
        self.second = "b" * 32
        self.prefix = self.first + self.second + "/"

    def connect(self, role, *, expected=None, ready="iris-ready", peer=None):
        self.entry.send(f"QA3/iris/{role}/{self.first}".encode())
        self.entry.send(f"{self.prefix}1/{ready}".encode())
        if role == "host":
            self.entry.send(f"{self.prefix}2/engine".encode())
        with patch.object(link.secrets, "token_hex", return_value=self.second):
            return link.Session(self.owner, peer or os.getpid(), expected or role)

    def test_both_connections_need_role_specific_challenges_and_monotonic_packets(self):
        wire = self.connect("host")
        self.assertEqual(self.entry.recv(160), f"QA3/owner/host/{self.second}".encode())
        wire.send("H")
        self.assertEqual(self.entry.recv(160), f"{self.prefix}1/H".encode())
        frame = f"{self.prefix}3/browser-locked".encode()
        self.entry.send(frame)
        self.assertEqual(wire.read(1), "browser-locked")
        self.entry.send(frame)
        with self.assertRaises(ValueError):
            wire.read(1)

    def test_wrong_kernel_sender(self):
        with self.assertRaisesRegex(ValueError, "wrong-peer"):
            self.connect("direct", peer=os.getpid() + 1)

    def test_no_direct_to_host_substitution(self):
        with self.assertRaises(ValueError):
            self.connect("direct", expected="host")

    def test_no_old_display_acknowledgment(self):
        with self.assertRaises(ValueError):
            self.connect("host", ready="host-display-blank")

    def test_eof_is_distinct_from_empty_or_trailing_packet(self):
        wire = self.connect("direct")
        self.assertEqual(self.entry.recv(160), f"QA3/owner/direct/{self.second}".encode())
        self.entry.send(b"")
        self.entry.send(f"{self.prefix}2/shutdown".encode())
        self.entry.close()
        for _ in range(2):
            with self.assertRaises(ValueError):
                wire.eof()
        wire.eof()

    def test_no_controller_chain_or_reaping_substitution(self):
        control = dict(topology="host", entry=3, owner=2, browser=4, pairs=2, authenticated=True, exited=True)
        rows = [dict(pid=3, parent=2, role="supervisor"), dict(pid=4, parent=3, role="browser")]
        data = dict(topology="host", control=control)
        link.verify(data, rows)
        for change in (dict(browser=3), dict(entry=4), dict(owner=3), dict(topology="direct"),
                       dict(pairs=1), dict(exited=False), dict(authenticated=1)):
            with self.subTest(keys=change.keys()), self.assertRaises(ValueError):
                link.verify(data | dict(control=control | change), rows)
        for bad in (rows[1:], [rows[0], rows[1] | dict(parent=2)],
                    rows + [dict(pid=5, parent=3, role="unknown")]):
            with self.assertRaises(ValueError):
                link.verify(data, bad)

    def test_different_process_counts_do_not_cross_layouts(self):
        self.assertEqual(link.topology_size("direct"), 13)
        self.assertEqual(link.topology_size("host"), 14)
        with self.assertRaises(ValueError):
            link.topology_size("inner")
