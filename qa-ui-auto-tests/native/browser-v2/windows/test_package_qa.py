"""QA envelope checks independent of Windows signing and the Rust installer."""
import base64
import hashlib
from pathlib import Path
import tempfile
import unittest

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from package_qa import MANIFEST, MODULE, PLATFORM, VERSION, signed_envelope


class PackageTests(unittest.TestCase):
    def test_streaming_signature_and_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample"
            content = b"signed bytes"
            path.write_bytes(content)
            digest = hashlib.sha256(content).hexdigest()
            public, detached = signed_envelope(path, digest)
            second, _ = signed_envelope(path, digest)
        self.assertNotEqual(public, second)
        encoded = base64.b64decode(public, validate=True).splitlines()[1]
        raw = base64.b64decode(encoded, validate=True)
        self.assertEqual(raw[:2], b"Ed")
        verifier = Ed25519PublicKey.from_public_bytes(raw[10:])
        _, packet, comment, outer = detached.splitlines()
        signed = base64.b64decode(packet, validate=True)
        self.assertEqual(signed[:10], b"ED" + raw[2:10])
        signature = signed[10:]
        verifier.verify(signature, hashlib.blake2b(content).digest())
        with self.assertRaises(InvalidSignature):
            verifier.verify(signature, hashlib.blake2b(content + b"!").digest())
        expected = (f"id={MODULE} version={VERSION} platform={PLATFORM} "
                    f"coreApiVersion=1 sha256={digest}").encode()
        self.assertEqual(comment, b"trusted comment: " + expected)
        binding = base64.b64decode(outer, validate=True)
        verifier.verify(binding, signature + expected)
        with self.assertRaises(InvalidSignature):
            verifier.verify(binding, signature + expected.replace(b"Version=1", b"Version=2"))

    def test_no_production_entry_or_permissions(self):
        self.assertEqual(MANIFEST["status"], "provisional")
        self.assertEqual(MANIFEST["platforms"], ["windows-x86_64"])
        self.assertEqual(MANIFEST["entry"], {"host": "runtime/taomni_cef_qa.exe", "protocol": 1})
        for key in ("permissions", "commands", "vaultFixedKeys", "backupPaths", "tabs", "legacyTables"):
            self.assertEqual(MANIFEST[key], [])


if __name__ == "__main__":
    unittest.main()
