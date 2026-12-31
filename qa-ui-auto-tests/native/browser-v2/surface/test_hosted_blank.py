"""Protocol regression tests without a CEF process."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from blank_peer import diagnostic_sites, handshake, observe
from hosted_blank import identify_service, manifest, service_key, sign


class BlankTests(unittest.TestCase):
    def test_service_lookup_only_accepts_sdk_mojo_names(self):
        lib = self.root / "fake"
        lib.write_bytes(b"\0demo.mojom.Test\0bad/path.mojom.Test\0")
        self.assertEqual(identify_service(lib, service_key(b"demo.mojom.Test")), "demo.mojom.Test")
        self.assertEqual(identify_service(lib, service_key(b"bad/path.mojom.Test")), "unknown")
        self.assertEqual(identify_service(lib, 0), "unknown")

    def test_sanitized_diagnostics(self):
        self.assertEqual(diagnostic_sites(b"[123:ERROR:gpu/a.cc(123)] /private/profile\n"
                                          b"[1:FATAL:app.mm:43] secret"), ["a.cc:123", "app.mm:43"])

    def test_rejection_cannot_release_frame(self):
        self.stream.recv.side_effect = [b"bootstrap v\nrefused unsandboxed\nrefused network\n"]
        record = {}
        with self.assertRaisesRegex(ValueError, "refused child"):
            handshake(self.stream, self.root, "v", record)
        self.assertEqual(record["events"][-2:], ["refused unsandboxed", "refused network"])
        self.stream.sendall.assert_not_called()

    @unittest.skipUnless(hasattr(__import__("os"), "getuid"), "POSIX runner")
    def test_failed_exec_closes_both_endpoints(self):
        with TemporaryDirectory() as scratch:
            root = Path(scratch)
            with patch("blank_peer.subprocess.Popen", side_effect=FileNotFoundError), self.assertRaises(FileNotFoundError):
                observe(root / "missing", root, "v", {})

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.frame = self.root / "view.bgra"
        self.frame.write_bytes(b"\xff" * 1600000)
        self.stream = Mock()

    def test_blank_heartbeat_and_shutdown_never_send_documents(self):
        self.stream.recv.side_effect = [b"boot", b"strap v\nlaunch gpu\nlaunch network\nlaunch renderer\n",
                                       b"created\nloaded-blank\nview-size 800 500\nblank\n",
                                       *[b"heartbeat\n"] * 3, b"closed\nshutdown\n"]
        record = {}
        audit = Mock(return_value={"blockers":["zygote:seccomp"]})
        handshake(self.stream, self.root, "v", record, audit)
        audit.assert_called_once_with()
        self.assertEqual(record["sandbox"]["blockers"], ["zygote:seccomp"])
        self.assertEqual(record["whitePixels"], 400000)
        self.assertEqual([c.args[0] for c in self.stream.sendall.call_args_list],
                         [b"H" + bytes(12)] * 3 + [b"Q" + bytes(12)])

    def test_reject_wrong_paint_release_and_duplicate_service(self):
        for events in [b"launch network\nlaunch network\n", b"released\n", b"closed\n", b"blank\n"]:
            self.frame.write_bytes(b"\0" * 1600000)
            self.stream.recv.side_effect = [b"bootstrap v\n" + events, b""]
            with self.assertRaises(ValueError):
                handshake(self.stream, self.root, "v", {})
        self.stream.sendall.assert_not_called()

    def test_key_removed_even_on_sign_failure(self):
        image = self.root / "image"
        image.mkdir()
        item = image / "child"
        item.write_bytes(b"example")
        original = manifest(image)
        item.write_bytes(b"replacement")
        self.assertNotEqual(original, manifest(image))
        key = self.root / "once.pem"
        key.write_bytes(b"fixture")
        with patch("hosted_blank.subprocess.run", side_effect=OSError()), self.assertRaises(OSError):
            sign(self.root, image)
        self.assertFalse(key.exists())
