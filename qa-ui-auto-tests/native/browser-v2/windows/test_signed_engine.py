"""Protocol regressions. No sockets, native input, trust store or CEF required."""
import sys
import unittest

from candidate import VERSION
from probe_modes import ENGINE_DIRECT, ENGINE_RELAY, validate_modes

if sys.platform == "win32":
    import struct
    from signed_engine import HEADER, PIXELS, Stream, verify_routes, EngineControl


class ProtocolScope(unittest.TestCase):
    def test_separate_scope_and_authorization_per_installation(self):
        for mode in (ENGINE_DIRECT, ENGINE_RELAY):
            validate_modes([mode])
            for other in ("install-ac-osr", mode, "window"):
                with self.assertRaises(ValueError):
                    validate_modes([mode, other])


@unittest.skipUnless(sys.platform == "win32", "Windows engine control")
class SignedEngineChecks(unittest.TestCase):
    def test_no_sdk_control_or_other_engine_can_start_an_origin(self):
        for change in ({"originalImages": {}}, {"purpose": "sdk-blank-only"}, {"releaseEligible": False},
                       {"mode": "install-ac-osr"}, {"cef": "156"}):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "signed CEF"):
                EngineControl(None, {}, {"mode": ENGINE_DIRECT, "cef": VERSION, **change}, None)

    def test_fragmented_pipe_reassembles_multiple_surfaces_and_bounds_length(self):
        stream = Stream()
        messages = struct.pack("<II", 5, 0) + b"P" + struct.pack("<II", 8, 1) + b"open"
        parsed = [msg for byte in messages for msg in stream.parse(bytes([byte]))]
        self.assertEqual(parsed, [(0, b"P"), (1, b"open")])
        for invalid in (4, PIXELS + 33, 0xffffffff):
            with self.assertRaises(ValueError):
                list(Stream().parse(struct.pack("<I", invalid)))

    def test_real_frame_shape_and_sequence_required(self):
        stream = Stream()
        frame = HEADER.pack(b"TB", 1, 1, 1, 1, 800, 500, 1) + bytes(PIXELS)
        self.assertEqual(stream.frame(frame)[0], 1)
        with self.assertRaises(ValueError):
            stream.frame(frame)
        for broken in (frame[:12], frame[:-1], b"NO" + frame[2:], frame[:8] + bytes(4) + frame[12:]):
            with self.assertRaises(ValueError):
                Stream().frame(broken)

    def test_no_proxy_credit_for_direct_success_or_untrusted_traffic(self):
        direct = ["http", "rejected-handshake"]
        relay = ["proxy-http", "http", "proxy-tls", "https", "proxy-reject", "rejected-handshake",
                 "proxy-refused"]
        verify_routes(direct, False)
        verify_routes(relay, True)
        for trace in (direct, relay[::-1], relay[:-1], relay + ["unexpected-http"], relay + ["http"]):
            with self.assertRaises(ValueError):
                verify_routes(trace, True)
        with self.assertRaises(ValueError):
            verify_routes(relay, False)
