"""In-process packet and observer unit tests. No browser, socket or child process."""
from dataclasses import replace
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

from bridge import Exchange, FRAME, SIZE, WIRE, command, read_frame
from posix_observer import Census, PLATFORMS, REQUIRED, check


def packet(action, tab=1, epoch=1, detail=0, x=0, y=0):
    return WIRE.pack(ord(action), tab, x, y, detail, epoch)


class BridgeTests(unittest.TestCase):
    def setUp(self):
        self.socket = Mock()
        self.pipe = Mock()
        self.exchange = Exchange(self.socket)

    def dispatch(self, data):
        self.socket.recv.return_value = data
        self.exchange.poll(self.pipe)

    def test_wire_shape_and_rejected_inputs(self):
        self.assertEqual(packet("C", 7, 0x04030201, 0, 799, 499),
                         bytes([67, 7, 31, 3, 243, 1, 0, 0, 1, 2, 3, 4]))
        for bad in ("https://example.invalid", b"Q", b"", b"H" * 13, packet("Q"), packet("H", 0),
                    packet("N", epoch=0), packet("C", x=800), packet("C", y=500),
                    packet("G", detail=3), packet("T", detail=0xd821), packet("P"),
                    packet("L", detail=3), packet("G", detail=1, y=10)):
            with self.subTest(data=bad), self.assertRaises(ValueError):
                command(bad)

    def test_hidden_retired_and_wrong_epoch_input_never_reaches_cef(self):
        for data in [packet("N"), packet("H", epoch=2)]:
            self.dispatch(data)
        with self.assertRaises(ValueError):
            self.dispatch(packet("C", epoch=2))
        self.dispatch(packet("V", epoch=2))
        self.dispatch(packet("N", 2, 2))
        for data in [packet("T", 1, 3, 65), packet("T", 2, 2, 65), packet("N", 1, 3)]:
            with self.assertRaises(ValueError):
                self.dispatch(data)
        self.dispatch(packet("X", 2, 3))
        with self.assertRaises(ValueError):
            self.dispatch(packet("A", 2, 4))
        self.assertEqual(self.pipe.call_count, 5)

    def test_one_slot_and_old_owner_ack(self):
        self.dispatch(packet("N"))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp).resolve()
            file = path / "view.bgra"
            file.write_bytes(bytes([1, 2, 3, 255]) * (SIZE // 4))
            self.exchange.event("view 1 2 11", path)
            self.assertFalse(file.exists())
            self.assertTrue(self.socket.send.call_args.args[0].startswith(FRAME.pack(1, 2, 11) + b"\3\2\1\xff"))
            for line in ("view 1 2 12", "state 1 3 1 2", "state 2 2 2 1", "state 1 2 1 8", "file secret"):
                with self.assertRaises(ValueError):
                    self.exchange.event(line, path)
            file.write_bytes(b"short")
            with self.assertRaises(ValueError):
                read_frame(path)
        self.dispatch(packet("N", 2, 2))
        for ack in (packet("P", 2, 3, 11), packet("P", 1, 2, 12)):
            with self.assertRaises(ValueError):
                self.dispatch(ack)
        self.dispatch(packet("P", 1, 2, 11))
        self.dispatch("close")
        self.assertTrue(self.exchange.closed)
        self.assertEqual(self.exchange.metrics["acks"], 1)

    def test_a_final_queued_frame_is_drained_after_close_without_sending(self):
        self.dispatch(packet("N"))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp).resolve()
            file = path / "view.bgra"
            file.write_bytes(bytes(SIZE))
            self.exchange.event("view 1 2 1", path)
            self.dispatch(packet("P", 1, 2, 1))
            self.dispatch("close")
            self.socket.send.reset_mock()
            file.write_bytes(bytes(SIZE))
            self.exchange.event("view 1 2 2", path)
            self.exchange.event("state 1 2 1 0", path)
            self.assertFalse(file.exists())
            self.socket.send.assert_not_called()
            self.assertEqual(self.exchange.metrics["acks"], 1)
            with self.assertRaises(ValueError):
                self.exchange.event("state 1 2 1 9", path)

    def test_missing_or_wrong_platform_evidence_is_not_authority(self):
        for platform, backend in PLATFORMS.items():
            roles = frozenset(REQUIRED | ({"zygote"} if platform.startswith("linux") else set()))
            sample = Census(platform, 77, "a" * 64, backend, roles, (), True, True, True)
            check(sample, sample, REQUIRED)
            for invalid in ({"roles": roles - {"gpu"}}, {"browser_pid": 88}, {"hardware": False},
                            {"refusals": ("zygote capability",)}, {"tree_complete": False}, {"offline": False},
                            {"runtime_digest": "b" * 64}, {"angle": "swiftshader"}):
                with self.assertRaises(ValueError):
                    check(sample, replace(sample, **invalid), REQUIRED)
