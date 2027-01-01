"""Offline contracts for the explicitly dispatched public network diagnostic."""
from io import BytesIO
import os
from pathlib import Path
import socket
import ssl
import unittest
from unittest.mock import MagicMock, patch

import yaml

import hosted_preflight as probe


class PublicPreflightTest(unittest.TestCase):
    def test_reviewed_matrix_is_exact_and_no_additional_target_can_be_injected(self):
        sites = list(probe.destinations(probe.MATRICES))
        self.assertEqual(len({url.hostname for _, _, url in sites}), 22)
        self.assertEqual(len({case for case, _, _ in sites}), 3)
        with self.assertRaisesRegex(ValueError, "Review"):
            list(probe.destinations({**probe.MATRICES, "other": {"unknown": "https://example.org/"}}))
        with patch.dict(os.environ, QA_BROWSER_PUBLIC_PREFLIGHT="", GITHUB_ACTIONS="true",
                        GITHUB_EVENT_NAME="workflow_dispatch"):
            with self.assertRaises(SystemExit):
                probe.main()
        with patch.dict(os.environ, QA_BROWSER_PUBLIC_PREFLIGHT="1", GITHUB_ACTIONS="true",
                        GITHUB_EVENT_NAME="schedule"):
            with self.assertRaises(SystemExit):
                probe.main()

    def test_mixed_answer_rejected_before_connect(self):
        site = next(probe.destinations(probe.MATRICES))
        for unsafe in ["127.0.0.1", "169.254.169.254", "10.0.0.1", "224.0.0.1", "::1", "::ffff:127.0.0.1"]:
            with (patch.object(socket, "getaddrinfo", return_value=[
                    (socket.AF_INET, 1, 6, "", ("1.1.1.1", 443)),
                    (socket.AF_INET6 if ":" in unsafe else socket.AF_INET, 1, 6, "", (unsafe, 443))]),
                  patch.object(socket, "socket") as dial):
                result = probe.observe(site)
                dial.assert_not_called()
                self.assertEqual(result["stage"], "dns")
                self.assertFalse(result["tls"])
                self.assertIsNone(result["status"])

    def test_tls_identity_and_redirects_are_never_ignored(self):
        site = next(probe.destinations(probe.MATRICES))
        for code in [None, 302, 403, 200]:
            sock, context = MagicMock(), MagicMock()
            raw = sock.__enter__.return_value
            stream = context.wrap_socket.return_value.__enter__.return_value
            stream.makefile.return_value = BytesIO((
                f"HTTP/1.1 {code} response\r\nLocation: https://127.0.0.1/\r\n"
                "Content-Type: text/html; charset=utf-8\r\nSet-Cookie: test=secret\r\n"
                "Content-Length: 6\r\n\r\nsecret"
            ).encode())
            if not code:
                context.wrap_socket.side_effect = ssl.SSLCertVerificationError("wrong name")
            with (patch.object(socket, "getaddrinfo",
                               return_value=[(socket.AF_INET, 1, 6, "", ("1.1.1.1", 443))]) as resolve,
                  patch.object(socket, "socket", return_value=sock) as dial,
                  patch.object(ssl, "create_default_context", return_value=context)):
                result = probe.observe(site)
            resolve.assert_called_once_with(site[2].hostname, 443, type=socket.SOCK_STREAM)
            dial.assert_called_once()
            raw.connect.assert_called_once_with(("1.1.1.1", 443))
            context.wrap_socket.assert_called_once_with(raw, server_hostname=site[2].hostname)
            self.assertEqual(result["status"], code)
            self.assertEqual(result["html"], code == 200)
            self.assertEqual(result["tls"], code is not None)
            self.assertEqual(stream.sendall.call_count, int(code is not None))
            self.assertNotIn("secret", str(result))

    def test_dispatch_isolated_from_scheduled_smoke_and_cef_runs(self):
        source = Path(__file__).resolve().parents[4] / ".github/workflows/qa-native.yml"
        workflow = yaml.safe_load(source.read_text(encoding="utf8"))
        inputs = workflow.get(True, workflow.get("on"))["workflow_dispatch"]["inputs"]
        self.assertIs(inputs["browser_public_preflight"]["default"], False)
        jobs = workflow["jobs"]
        self.assertIn("!inputs.browser_public_preflight", jobs["native"]["if"])
        self.assertIn("!inputs.browser_public_preflight", jobs["browser-posix-build"]["if"])
        check = jobs["browser-public-preflight"]
        self.assertEqual(check["if"], "github.event_name == 'workflow_dispatch' && inputs.browser_public_preflight")
        self.assertEqual(check["permissions"], {"contents": "read"})
        self.assertEqual(check["strategy"]["matrix"]["os"], ["ubuntu-24.04", "macos-15"])
        self.assertIs(check["steps"][0]["with"]["persist-credentials"], False)
        self.assertNotIn("TAOMNI_QA_BROWSER_PUBLIC", str(check))
