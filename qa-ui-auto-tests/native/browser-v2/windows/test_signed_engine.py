"""Protocol regressions. No sockets, native input, trust store or CEF required."""
import sys
import unittest

from candidate import VERSION, bootstrap
from origins import blocked_target
from route_proof import check_routes
from probe_modes import ENGINE_DIRECT, ENGINE_RELAY, validate_modes

if sys.platform == "win32":
    import struct
    from signed_engine import HEADER, PIXELS, Stream, verify_routes, EngineControl


def authenticated_route():
    return ["proxy-challenge", "proxy-authenticated", "proxy-http", "http",
            "proxy-authenticated", "proxy-ws-dns", "ws-rtc-disabled",
            "proxy-authenticated", "proxy-tls", "https", "proxy-authenticated", "proxy-reject",
            "rejected-handshake", "proxy-authenticated", "proxy-refused"]


class ProtocolScope(unittest.TestCase):
    def test_rejections_are_bounded_and_never_contain_a_user_url(self):
        for request, expected in (
            (b"CONNECT www.google.com:443 HTTP/1.1", "CONNECT-search-443"),
            (b"GET http://connectivitycheck.gstatic.com/test?secret HTTP/1.1", "GET-connectivity-80"),
            (b"CONNECT local.invalid:444 HTTP/1.1", "CONNECT-other-444"),
            (b"GET http://example.invalid:99999/test HTTP/1.1", "invalid-target"),
            (b"GET http://user:password@example.invalid/ HTTP/1.1", "invalid-target"),
            (b"GET / HTTP/1.1", "invalid-target"),
            (b"CONNECT hostname HTTP/2", "invalid-method"),
        ):
            self.assertEqual(blocked_target(request), expected)

    def test_hidden_or_missing_denial_log_cannot_pass_offline_review(self):
        events = [bootstrap(VERSION), "check network", "check gpu", "navigation failed",
                  "navigation failed", "closed", "shutdown", "normal-exit"]
        data = dict(mode=ENGINE_RELAY, cef=VERSION, tls=dict(restored=True, certificateSha256="A" * 64),
                    origins=authenticated_route(), relayAnswers=1)
        for change in ({}, {"blockedDestinations": ["CONNECT-search-443"]}):
            with self.assertRaisesRegex(ValueError, "unexpected proxy destinations"):
                check_routes({**data, **change}, events)
        check_routes({**data, "blockedDestinations": []}, events)
        for answers in (None, True, 0, 2):
            with self.assertRaisesRegex(ValueError, "missing native challenge"):
                check_routes({**data, "blockedDestinations": [], "relayAnswers": answers}, events)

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
        direct = ["http", "ws-rtc-disabled", *("tab-" + str(i) for i in range(2, 21)), "rejected-handshake"]
        relay = authenticated_route()
        for field in ("proxy-challenge", "proxy-authenticated", "ws-rtc-disabled", "proxy-ws-dns"):
            with self.assertRaises(ValueError):
                verify_routes([item for item in relay if item != field], True)
        with self.assertRaises(ValueError):
            verify_routes(direct[:4] + direct[5:], False)
        verify_routes(direct, False)
        verify_routes(relay, True)
        for trace in (direct, relay[::-1], relay[:-1], relay + ["unexpected-http"],
                      relay + ["unexpected-proxy"], relay + ["http"]):
            with self.assertRaises(ValueError):
                verify_routes(trace, True)
        with self.assertRaises(ValueError):
            verify_routes(relay, False)
