"""Offline checks of network evidence. No socket, certificate store or desktop."""
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

import yaml

from qa_ui_auto.fixtures import browser_windows_network as fixture
from qa_ui_auto.steps import StepError


class Peer:
    def __init__(self, data):
        self.stream = BytesIO(data)

    def recv(self, amount):
        return self.stream.read(min(amount, 7))


class InstalledNetwork(TestCase):
    def test_context_and_process_receipts_must_agree(self):
        good = dict(transport="restrictedFixture", sandbox="enabled")
        self.assertTrue(fixture.restricted(good, True))
        self.assertFalse(fixture.restricted(good, False))
        self.assertTrue(fixture.restricted({}, False))
        for row in [{}, dict(good, transport="chromeDefault"), dict(good, sandbox="unknown")]:
            self.assertFalse(fixture.restricted(row, True))

    def test_host_receipt_keeps_the_three_retirement_vetoes_and_original_tests(self):
        from qa_ui_auto.fixtures.browser_windows_host import REQUIRED
        self.assertEqual(len(set(REQUIRED)), 16)
        self.assertEqual(sum("::recovery::" in test for test in REQUIRED), 3)
        for name in REQUIRED:
            self.assertTrue(name.startswith(("installed::", "integration::", "job::", "tests::")))

    def test_udp_guard_reports_empty_and_full_size_datagrams_and_closes_even_on_failure(self):
        from unittest.mock import Mock

        guard = fixture.secure.DatagramGuard.__new__(fixture.secure.DatagramGuard)
        for payload in (b"", b"x", b"x" * 1200, b"x" * 65507):
            def receive(size):
                if size < len(payload):
                    raise OSError(10040, "short receive on Windows")
                return payload

            guard.listener = Mock()
            guard.listener.recv.side_effect = receive
            with self.assertRaisesRegex(OSError, "Unexpected UDP traffic"):
                guard.close()
            guard.listener.close.assert_called_once()
        guard.listener = Mock()
        guard.listener.recv.side_effect = BlockingIOError
        guard.close()
        guard.listener.close.assert_called_once()

    def test_workers_require_secure_same_origin_for_transport_challenge(self):
        from unittest.mock import Mock, patch

        with patch.object(fixture.time, "sleep"):
            for phase, color in fixture.COLORS.items():
                peer = Mock()
                fixture.document(peer, phase, 9948)
                headers, body = peer.sendall.call_args.args[0].split(b"\r\n\r\n")
                self.assertIn(b"Content-Length: " + str(len(body)).encode(), headers)
                self.assertIn(b"default-src 'none'", headers)
                self.assertIn(b"RTCPeerConnection", body)
                self.assertIn(b"WebTransport", body)
                marker = b"#" + color.encode()
                self.assertEqual(body.count(marker), 1)
                self.assertIn(b"worker-src blob:", headers)
                self.assertIn(b"new Worker(", body)
                self.assertIn(b"new SharedWorker(", body)
                self.assertLess(body.index(b"await Promise.all("), body.index(marker))
                if phase in {"trusted", "tunneled"}:
                    self.assertIn(b"connect-src 'self'\r\nAlt-Svc: h3=\":9948\"; ma=60", headers)
                    self.assertIn(b"new WebTransport(endpoint)", body)
                    self.assertIn(b'frameProbe(endpoint) {\n  "use strict";', body)
                    self.assertIn(b"await probe(endpoint, child.contentWindow)", body)
                    self.assertIn(b"frameProbe(endpoint)]", body)
                    self.assertIn(b"isSecureContext", body)
                    self.assertLess(body.index(b"await fetch("), body.index(marker))
                else:
                    self.assertNotIn(b"Alt-Svc", headers)
                    self.assertNotIn(b"fetch(", body)

    def test_secure_receipt_requires_both_workers_and_frame_on_the_tls_authority(self):
        origin = b"127.0.0.1:9948"
        get = b"GET /trusted/result/blocked/absent/blocked HTTP/1.1"
        parse = fixture.secure.report
        self.assertEqual(parse(get, origin, origin), ("trusted", "blocked", "absent", "blocked"))
        self.assertIsNone(parse(get, b"127.0.0.1:9949", origin))
        for bad in (get.replace(b"blocked", b"error"), get.replace(b"/absent", b""),
                    get.replace(b"/blocked HTTP", b" HTTP"), get.replace(b"/blocked HTTP", b"/ok HTTP"),
                    get.replace(b"trusted", b"outside"), get + b" ", get.replace(b"GET", b"POST")):
            self.assertIsNone(parse(bad, origin, origin))

    def test_direction_and_exact_phase_order_are_part_of_the_case(self):
        for case, phases in fixture.FLOWS.items():
            with self.subTest(case=case):
                file, = (fixture.ROOT / "qa-ui-auto-tests/cases").glob(case + "-*.testcase.yaml")
                raw = yaml.safe_load(file.read_bytes())
                self.assertEqual(raw["native_platforms"], ["Windows"])
                self.assertEqual(raw["modes"], ["native"])
                self.assertEqual(raw["fixtures"], ["reset_db", "browser_windows_network"])
                observed = tuple(s["assert_windows_network"] for s in raw["steps"]
                                 if "assert_windows_network" in s)
                self.assertEqual(observed, phases)
                self.assertEqual(phases[1::2], tuple("end-" + p for p in phases[::2]))
                for p in phases[::2]:
                    self.assertIn(p, {"invalid", "refused"} | fixture.COLORS.keys())

    def test_public_leaf_receipts_do_not_accept_wrong_or_partial_pins(self):
        with TemporaryDirectory() as root:
            path = Path(root).resolve() / "ready"
            fixture.publish(path, b"A" * 64)
            fixture.receipt(path, b"A" * 64)
            with self.assertRaises(StepError):
                fixture.receipt(path, b"B" * 64)
            with self.assertRaises(StepError):
                fixture.receipt(path, b"A" * 64 + b"\n")

    def test_desktop_update_is_rejected_and_a_browser_lookalike_still_fails(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch

        for desktop in (True, False):
            n = SimpleNamespace(site=b"document.taomni.test:6053", authority=b"127.0.0.1:9948",
                                desktop=Path("qa-desktop"), rejected_updates=[], reject=Mock())
            server = SimpleNamespace(key="proxy", network=n)
            peer = Peer(b"CONNECT github.com:443 HTTP/1.1\r\nHost: github.com:443\r\n\r\n")
            peer.sendall = Mock()
            peer.settimeout = Mock()
            with patch.object(fixture, "desktop_connection", return_value=desktop):
                fixture.Request(peer, ("127.0.0.1", 10000), server)
            if desktop:
                self.assertEqual(n.rejected_updates, [True])
                self.assertTrue(peer.sendall.call_args.args[0].startswith(b"HTTP/1.1 403 "))
                n.reject.assert_not_called()
            else:
                self.assertEqual(n.rejected_updates, [])
                n.reject.assert_called_once_with("proxy-unexpected-authority")
                peer.sendall.assert_not_called()

    def test_request_fragmentation_authority_and_credentials(self):
        head = b"GET /direct HTTP/1.1"
        host = b"Host: document.taomni.test:6053"
        complete = head + b"\r\n" + host + b"\r\n"
        self.assertEqual(fixture.read_request(Peer(complete + b"\r\n")), (head, host[6:]))
        for extra in [b"host: other.test", b"Authorization: x", b"PRoXY-AUTHorization: x",
                      b"Host : other.test", b"malformed", b": x", b"X: " + b"a" * 16400]:
            with self.assertRaises(ValueError):
                fixture.read_request(Peer(complete + extra + b"\r\n\r\n"))
        with self.assertRaises(ValueError):
            fixture.read_request(Peer(head + b"\r\n\r\n"))
        with self.assertRaises(EOFError):
            fixture.read_request(Peer(complete))
