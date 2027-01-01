"""Synthetic bundle payloads only. Do not start an installer."""
from hashlib import sha256
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from bundle_identity import UNKNOWN, TYPES, compare, inspect


class BundleIdentity(TestCase):
    def test_only_one_exact_kind_change_is_allowed(self):
        source = b"test-image-" + UNKNOWN + b"-tail"
        for kind, marker in TYPES.items():
            payload = source.replace(UNKNOWN, marker)
            self.assertEqual(compare(source, payload, kind)["marker"], len(b"test-image-"))
            for bad in [source, payload[:-1], payload + b"x", b"x" + payload[1:], payload + marker]:
                with self.assertRaises(ValueError):
                    compare(source, bad, kind)
            with self.assertRaises(ValueError):
                compare(source + UNKNOWN, payload + UNKNOWN, kind)

    def test_no_plugin_runtime_can_be_embedded_in_a_core_installer(self):
        with TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            app = base / "taomni.exe"
            app.write_bytes(UNKNOWN)
            metadata = {"identifier": "com.taomni.app.qa", "profile": "release",
                        "binary_sha256": sha256(UNKNOWN).hexdigest()}
            (base / "taomni.exe.qa-identity.json").write_text(json.dumps(metadata))
            contents = base / "extracted"
            contents.mkdir()
            (contents / "taomni.exe").write_bytes(TYPES["msi"])
            self.assertEqual(inspect(app, contents, "msi")["kind"], "msi")
            for forbidden in ["libCEF.dll", "tao-browser", "a.taomni-plugin", "en-US.pak"]:
                file = contents / forbidden
                file.write_bytes(b"unexpected")
                with self.assertRaises(ValueError):
                    inspect(app, contents, "msi")
                file.unlink()
            app.write_bytes(UNKNOWN + b"x")
            with self.assertRaises(ValueError):
                inspect(app, contents, "msi")
