"""A signed, authenticated blank must never substitute for a navigable session."""
import os
from pathlib import Path
import socket
import unittest
from unittest.mock import patch

from control import admit, Link
from control_review import authorized_release, review
import probe
from test_control_admission import pending
from test_control_review import complete, model_zygote


@model_zygote
class OrderComparison(unittest.TestCase):
    def session(self, study, answer, *, display=False):
        reader, writer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        self.addCleanup(reader.close)
        self.addCleanup(writer.close)
        reader.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        writer.settimeout(1)
        link = Link(reader, os.getpid())
        mine, theirs = "1" * 32, "a" * 32
        writer.sendall(("QA2/client/" + theirs).encode())
        writer.sendall((theirs + mine + "/1/" + answer).encode())
        with patch("control.secrets.token_hex", return_value=mine):
            link.accept("client", gpu_order=study, display_blank=display)
        expected = "QA2/pid-blank/" if display else "QA2/gpu-order/" if study else "QA2/owner/"
        self.assertEqual(writer.recv(160), (expected + mine).encode())
        return link, writer, (theirs + mine + "/").encode()

    def test_blank_connection_cannot_write_a_fixture_command(self):
        link, writer, prefix = self.session(True, "gpu-order-blank")
        link.send("ping")
        self.assertEqual(writer.recv(160), prefix + b"1/ping")
        with self.assertRaisesRegex(ValueError, "unsupported-command"):
            link.send("fixture")
        link.send("close")
        self.assertEqual(writer.recv(160), prefix + b"2/close")
        with self.assertRaisesRegex(ValueError, "invalid-handshake"):
            link.accept("client")

    def test_display_probe_has_its_own_authenticated_blank_only_challenge(self):
        link, writer, prefix = self.session(False, "display-blank", display=True)
        link.send("ping")
        self.assertEqual(writer.recv(160), prefix + b"1/ping")
        with self.assertRaisesRegex(ValueError, "unsupported-command"):
            link.send("fixture")
        link.send("close")
        self.assertEqual(writer.recv(160), prefix + b"2/close")
        for wrong in ("gpu-order-blank", "accepted"):
            with self.assertRaisesRegex(ValueError, "unacknowledged-session"):
                self.session(False, wrong, display=True)
        for study in (False, True):
            with self.assertRaisesRegex(ValueError, "unacknowledged-session"):
                self.session(study, "display-blank")
        for role, study in (("client", True), ("host", False)):
            with self.assertRaisesRegex(ValueError, "invalid-handshake"):
                Link(None, 0).accept(role, gpu_order=study, display_blank=True)

    def test_display_comparison_is_never_an_admission(self):
        for tag in (True, 1, False, None):
            trial, full = pending(False), complete(False)
            trial["displayBlankControl"] = full["displayBlankControl"] = tag
            self.assertFalse(admit(trial))
            self.assertFalse(authorized_release(full))
            self.assertIn("blank-only-display", review(full))

    def test_session_types_are_not_interchangeable(self):
        for study, reply in ((False, "gpu-order-blank"), (True, "accepted")):
            with self.assertRaisesRegex(ValueError, "unacknowledged-session"):
                self.session(study, reply)
        link, _, _ = self.session(False, "accepted")
        self.assertFalse(link.blank_only)
        with self.assertRaisesRegex(ValueError, "invalid-handshake"):
            Link(None, 0).accept("host", gpu_order=True)

    def test_order_study_cannot_be_admitted_even_with_all_the_usual_proofs(self):
        for tag in (True, False, None, 1):
            trial, full = pending(False), complete(False)
            self.assertTrue(admit(trial))
            self.assertTrue(authorized_release(full))
            trial["gpuOrderControl"] = full["gpuOrderControl"] = tag
            self.assertFalse(admit(trial))
            self.assertFalse(authorized_release(full))
            self.assertIn("blank-only-gpu-order", review(full))

    def test_signed_order_probe_has_a_separate_scope(self):
        flags = dict(x11=False, nested=False, matrix=False, loss=False)
        for name in (*flags, "gpu_order"):
            with self.assertRaisesRegex(ValueError, "separate GPU order report"):
                probe.run(Path("."), Path("."), **{**flags, name: True}, display_blank=True)
        for name in flags:
            with self.assertRaisesRegex(ValueError, "separate GPU order report"):
                probe.run(Path("."), Path("."), **{**flags, name: True}, gpu_order=True)
