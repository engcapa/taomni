"""Contract checks only. No installed host, engine, networking or platform trust."""
from __future__ import annotations

import base64
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build
import posix_runtime
import runtime


class ComparisonTests(unittest.TestCase):
    def test_archive_binds_the_host_inventory_and_each_member(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw).resolve()
            manifest = build.MODULE / "module.json"
            (root / "module.json").write_bytes(manifest.read_bytes())
            frontend = root / "dist/frontend/index.js"
            frontend.parent.mkdir(parents=True)
            frontend.write_bytes(b"renderer test")
            host, engine = root / "host", root / "engine"
            host.write_bytes(b"host test")
            engine.write_bytes(b"engine test")
            signer = build.Signer()
            data = runtime.canonical({"files": {"app": {"bytes": engine.stat().st_size,
                                                       "sha256": runtime.digest(engine)}}})
            dest = root / "test"
            with patch.object(build, "MODULE", root):
                info = build.package(dest, signer, host, data, {"app": (engine, True)}, build.BASE)
                engine.write_bytes(b"changed")
                with self.assertRaisesRegex(ValueError, "changed"):
                    build.package(root / "bad", signer, host, data, {"app": (engine, True)}, build.BASE)
                self.assertFalse((root / "bad/pin").exists())
            archive = dest / "browser.taomni-plugin"
            self.assertEqual(info["sha256"], runtime.digest(archive))
            self.assertEqual(info["pin"].split(":")[:4], [
                runtime.current(), build.BASE, info["sha256"], hashlib.sha256(data).hexdigest()])
            with zipfile.ZipFile(archive) as source:
                checksums = source.read("SHA256SUMS").decode().splitlines()
                self.assertEqual(len(checksums), len(source.namelist()) - 1)
                for line in checksums:
                    sha, member = line.split("  ", 1)
                    self.assertEqual(hashlib.sha256(source.read(member)).hexdigest(), sha)
                payload = json.loads(source.read("module.json"))
                self.assertEqual(payload["platforms"], [runtime.current()])
                self.assertEqual(payload["entry"]["host"], build.HOST)
            public = base64.b64decode(signer.public).splitlines()[1]
            key = Ed25519PublicKey.from_public_bytes(base64.b64decode(public)[10:])
            lines = (dest / "browser.minisig").read_bytes().splitlines()
            signature = base64.b64decode(lines[1])[10:]
            key.verify(signature, hashlib.blake2b(archive.read_bytes()).digest())
            key.verify(base64.b64decode(lines[3]), signature + lines[2].removeprefix(b"trusted comment: "))
            self.assertIn(info["sha256"].encode(), lines[2])

    def test_unsafe_members_and_modifications_are_rejected(self):
        with tempfile.TemporaryDirectory() as raw:
            file = Path(raw).resolve() / "sample"
            file.write_bytes(b"test")
            for name in ["../escape", "a//b", "bad:path", "bad\\name", "/root", "A\nB"]:
                with self.assertRaises(ValueError):
                    posix_runtime.add({}, name, file, True)
            files = {}
            posix_runtime.add(files, "exe", file, True)
            with self.assertRaisesRegex(ValueError, "invalid runtime name"):
                posix_runtime.add(files, "exe", file)
            with self.assertRaisesRegex(ValueError, "inventory mismatch"):
                runtime.inventory(b'{"files":{}}', files)

    def test_receipt_rejects_replaced_archive_key_or_commit(self):
        with tempfile.TemporaryDirectory() as root, patch.object(build, "clean_source", return_value="a"):
            stage = Path(root)
            folder = stage / "current"
            folder.mkdir()
            archive = folder / "browser.taomni-plugin"
            archive.write_bytes(b"test")
            sha = runtime.digest(archive)
            pin = ":".join([runtime.current(), build.BASE, sha, "index", "payload", "key"])
            (folder / "pin").write_text(pin)
            (folder / "browser.minisig").write_bytes(b"fixture")
            item = {"version": build.BASE, "pin": pin, "sha256": sha, "index": "index"}
            record = {"schema": 3, "platform": runtime.current(), "source": "a", "current": item}
            (stage / "receipt.json").write_bytes(runtime.canonical(record))
            self.assertEqual(build.read_receipt(stage, False), record)
            with patch.object(build, "clean_source", return_value="b"), self.assertRaisesRegex(ValueError, "stale"):
                build.read_receipt(stage, False)
            (folder / "pin").write_text(pin + "other")
            with self.assertRaisesRegex(ValueError, "changed"):
                build.read_receipt(stage, False)
            (folder / "pin").write_text(pin)
            archive.write_bytes(b"tampered")
            with self.assertRaisesRegex(ValueError, "changed"):
                build.read_receipt(stage, False)

    def test_no_evidence_from_zero_selected_tests(self):
        with tempfile.TemporaryDirectory() as root:
            stage = Path(root)
            receipt = {"source": "x", "current": {"sha256": "x"}}
            with patch.object(build, "read_receipt", return_value=receipt), \
                    patch.object(build.subprocess, "run") as run:
                run.return_value.stdout = "running 0 tests\ntest result: ok. 0 passed"
                with self.assertRaisesRegex(ValueError, "missing, filtered"):
                    build.run_fixture(stage, False)


if __name__ == "__main__":
    unittest.main()
