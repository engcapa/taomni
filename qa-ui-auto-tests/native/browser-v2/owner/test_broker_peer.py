"""Kernel credentials and direction must corroborate the two live services."""
from copy import deepcopy
import os
import socket
import unittest
from unittest.mock import patch

import build_owner
import broker_peer
import service_view
from test_service_view import sample


class Endpoints(unittest.TestCase):
    def test_unnamed_one_way_socket(self):
        writer, reader = socket.socketpair(type=socket.SOCK_SEQPACKET)
        with writer, reader:
            with self.assertRaises(ValueError):
                broker_peer.endpoint(writer, os.getpid(), writer=True)
            writer.shutdown(socket.SHUT_RD)
            reader.shutdown(socket.SHUT_WR)
            one = broker_peer.endpoint(writer, os.getpid(), writer=True)
            two = broker_peer.endpoint(reader, os.getpid(), writer=False)
            self.assertNotEqual(one, two)
            self.assertEqual(one, broker_peer.endpoint(writer, os.getpid(), writer=True))
            for sock, owner, direction in ((reader, os.getppid(), False), (writer, os.getpid(), False),
                                           (reader, os.getpid(), True)):
                with self.assertRaises(ValueError):
                    broker_peer.endpoint(sock, owner, writer=direction)
            reader.close()
            with self.assertRaises(ValueError):
                broker_peer.endpoint(writer, os.getpid(), writer=True)

    def test_wrong_socket_type(self):
        writer, reader = socket.socketpair()
        with writer, reader, self.assertRaises(ValueError):
            writer.shutdown(socket.SHUT_RD)
            broker_peer.endpoint(writer, os.getpid(), writer=True)

    def test_replaced_socket_extra_child_and_partial_census(self):
        data = sample()
        first = (service_view.identity(data["roles"][:3]), (), (b"a", b"b"))
        second = (service_view.identity(data["roles"][3:]), (), (b"c", b"d"))
        current = broker_peer.Session()
        with patch.object(broker_peer, "observe", side_effect=[first, second, first, second,
                                                               (*first[:2], (b"x", b"y"))]):
            current.check(data, 3, 0)
            current.check(data, 3, 0)
            with self.assertRaises(ValueError):
                current.check(data, 3, 0)
        for change in (dict(gaps=[{}]), dict(processCount=7), dict(blockers=["process-churn"])):
            with self.assertRaises(ValueError):
                current.check(data | change, 3, 0)
        bad = deepcopy(data)
        bad["roles"].append({"pid": 99, "role": "unknown"})
        bad["processCount"] += 1
        with patch.object(broker_peer, "observe", side_effect=[first, second]), self.assertRaises(ValueError):
            current.check(bad, 3, 0)


class HardwareArguments(unittest.TestCase):
    def test_separate_request_never_accepts_a_software_switch_or_an_alias(self):
        cpu = b"/proc/self/exe\0--type=gpu-process\0--use-gl=disabled\0--gpu-sandbox-failures-fatal=yes"
        good = cpu.replace(b"--use-gl=disabled", b"--use-angle=gl-egl\0--use-gl=angle")
        self.assertTrue(service_view.hardware_request(good, "gpu-process"))
        for bad in (cpu, good.replace(b"gl-egl", b"swiftshader"), good.replace(b"=yes", b"=no"),
                    good.replace(b"--use-gl", b"-use-gl"), good + b"\0--use-angle=gl-egl",
                    good + b"\0--disable-gpu-compositing", good + b"\0--disable-gpu-sandbox",
                    good + b"\0--", good + b"\0--use-vulkan=swiftshader"):
            with self.subTest(command=bad):
                self.assertFalse(service_view.hardware_request(bad, "gpu-process"))
        self.assertFalse(service_view.hardware_request(good, "network"))
