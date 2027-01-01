"""Offline guards on comparison evidence and on the limited host interrupter."""
from __future__ import annotations

import base64
import hashlib
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import monitor, package
from qa_ui_auto.steps import StepError


class PackageGuardTests(unittest.TestCase):
    def test_envelope_rejects_relabelled_platform_member_and_changed_payload(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        key = Ed25519PrivateKey.generate()
        def enc(value):
            return base64.b64encode(value).decode("ascii")
        kid = b"key-id01"
        public = enc(b"untrusted comment: test\n" + base64.b64encode(b"Ed" + kid + key.public_key().public_bytes_raw()))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory).resolve() / package.ARCHIVE
            path.write_bytes(b"test-only")
            content = hashlib.sha256(path.read_bytes()).hexdigest()
            signature = key.sign(hashlib.blake2b(path.read_bytes()).digest())
            comment = (f"id={package.NAME} version=0.2.0 platform={package.target()} "
                       f"coreApiVersion=1 sha256={content}")
            envelope = "\n".join(["untrusted comment: test", enc(b"ED" + kid + signature),
                                  "trusted comment: " + comment,
                                  enc(key.sign(signature + comment.encode("ascii")))])
            package.authenticate(path, envelope, public, content, "0.2.0")
            for field in ("version", "platform", "sha256", "coreApiVersion"):
                with self.assertRaises(StepError):
                    package.authenticate(path, envelope.replace(field+"=", field+"=x"), public, content, "0.2.0")
            with self.assertRaises(StepError):
                package.authenticate(path, envelope, public, content, "0.2.1")
            path.write_bytes(b"test-only!")
            with self.assertRaises(StepError):
                package.authenticate(path, envelope, public, content, "0.2.0")

    def test_a_different_or_shared_marker_never_proves_release(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            path = root / ".cef-owner"
            path.write_bytes(b"a" * 36)
            identity = monitor.identity(path)
            link = root / "copy"
            link.hardlink_to(path)
            with self.assertRaises(StepError):
                monitor.identity(path)
            link.unlink()
            path.rename(link)
            path.write_bytes(b"b" * 36)
            self.assertNotEqual(monitor.identity(path), identity)
            path.write_bytes(b"short")
            with self.assertRaises(StepError):
                monitor.identity(path)

    def test_unknown_process_roles_and_ambiguous_arguments_fail_closed(self):
        self.assertEqual(monitor.classify(["engine"]), "browser")
        self.assertEqual(monitor.classify(["engine", "--type=utility",
                                          "--utility-sub-type=network.mojom.NetworkService"]), "network")
        self.assertEqual(monitor.classify(["engine", "--type=utility"]), "unknown")
        with self.assertRaises(StepError):
            monitor.classify(["engine", "--type=renderer", "--type=zygote"])

    def test_interruption_requires_live_original_parent_and_archive_digest(self):
        host = Mock()
        instance = monitor.Census(Mock(), host, [Mock()], {}, {}, {})
        with patch.object(monitor, "discover", return_value=(Mock(), host)):
            with self.assertRaises(StepError):
                instance.interrupt(None)
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(monitor, "discover", return_value=(instance.desktop, host)), \
                patch.object(monitor, "alive", return_value=True):
            path = Path(directory) / "fixture"
            path.write_bytes(b"changed")
            host.exe.return_value = str(path)
            with self.assertRaises(StepError):
                instance.interrupt(SimpleNamespace(record={"current": {"host": "a" * 64}}))
            host.kill.assert_not_called()


if __name__ == "__main__":
    unittest.main()
