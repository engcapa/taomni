"""Adversarial file-state controls over synthetic, disposable fixtures only."""
from __future__ import annotations

import base64
import hashlib
import os
from pathlib import Path
import stat
from tempfile import TemporaryDirectory
import unittest
import zipfile

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from build_candidate import file_record
import runtime_tree as tree
import signed_package as qa


class Envelopes(unittest.TestCase):
    def test_signed_graphics_pair_must_match_both_observed_files(self):
        pair = {name.rsplit(".", 2)[0]: {"target": name, "bytes": size, "sha256": sha}
                for name, (size, sha) in qa.OBSERVED_GRAPHICS.items()}
        qa.check_observer_graphics(pair)
        for name, item in pair.items():
            for change in ({"target": name}, {"bytes": item["bytes"] + 1}, {"sha256": "0" * 64}):
                with self.assertRaises(ValueError):
                    qa.check_observer_graphics(pair | {name: item | change})
            with self.assertRaises(ValueError):
                qa.check_observer_graphics({name: item})
            with self.assertRaises(ValueError):
                qa.check_observer_graphics(pair | {"libOther.so": item})

    def test_cpu_view_uses_a_distinct_signed_version_without_new_commands(self):
        self.assertEqual(len(set(qa.ALL_VERSIONS)), 5)
        for version in qa.HOSTED:
            manifest = qa.manifest(version)
            self.assertEqual(manifest["version"], version)
            self.assertEqual(manifest["commands"], ["cefqa/open", "cefqa/close"])
            self.assertEqual(manifest["permissions"], [])
        for version in (qa.VERSION, qa.NEXT):
            self.assertEqual(qa.manifest(version)["commands"], [])
        with self.assertRaises(ValueError):
            qa.manifest("0.0.5")

    def test_signer_is_ephemeral_and_binds_version_platform_and_bytes(self):
        signer = qa.Signer()
        self.assertNotEqual(signer.public, qa.Signer().public)
        packet = base64.b64decode(base64.b64decode(signer.public).splitlines()[-1])
        self.assertEqual(packet[:2], b"Ed")
        key = Ed25519PublicKey.from_public_bytes(packet[10:])
        with TemporaryDirectory() as root:
            archive = Path(root) / "test"
            archive.write_bytes(b"QA archive")
            digest = qa.digest(archive)
            sidecar = signer.envelope(archive, qa.VERSION, digest)
            lines = sidecar.splitlines()
            proof = base64.b64decode(lines[1])
            self.assertEqual(proof[:2], b"ED")
            self.assertEqual(proof[2:10], packet[2:10])
            comment = lines[2].removeprefix(b"trusted comment: ")
            self.assertEqual(comment, (
                f"id={qa.MODULE} version={qa.VERSION} platform=linux-x86_64 coreApiVersion=1 sha256={digest}"
            ).encode("ascii"))
            signature = proof[10:]
            key.verify(signature, hashlib.blake2b(archive.read_bytes()).digest())
            outer = base64.b64decode(lines[3])
            key.verify(outer, signature + comment)
            with self.assertRaises(InvalidSignature):
                key.verify(outer, signature + comment.replace(qa.VERSION.encode(), qa.NEXT.encode()))
            with self.assertRaises(InvalidSignature):
                key.verify(signature, hashlib.blake2b(b"changed").digest())
            with self.assertRaises(ValueError):
                signer.envelope(archive, "1.0.0", digest)
            self.assertEqual(list(Path(root).iterdir()), [archive])

    def test_no_production_features_or_paths(self):
        for version in (qa.VERSION, qa.NEXT):
            manifest = qa.manifest(version)
            self.assertEqual(manifest["status"], "provisional")
            self.assertEqual(manifest["platforms"], ["linux-x86_64"])
            for key in ("commands", "permissions", "tabs", "legacyTables", "backupPaths", "vaultFixedKeys"):
                self.assertEqual(manifest[key], [])
        with self.assertRaises(ValueError):
            qa.manifest("0.6.15")

    def test_sdk_commands_are_confined_to_the_separate_artifact(self):
        sdk = qa.manifest(qa.SDK)
        self.assertEqual(sdk["commands"], ["cefqa/open", "cefqa/close"])
        self.assertEqual({**sdk, "version": qa.VERSION, "commands": []}, qa.manifest(qa.VERSION))
        with self.assertRaises(ValueError):
            qa.write_archive(None, Path("/unused"), None, qa.SDK)

    def test_checksums_and_exact_zip_entries(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for kind in ("extra", "changed", "wrong-sums", "valid"):
                path = root / kind
                with zipfile.ZipFile(path, "x") as package:
                    package.writestr(qa.zip_entry("runtime/host", True),
                                     b"host" if kind != "changed" else b"Host")
                    package.writestr(qa.zip_entry("SHA256SUMS"), b"wrong" if kind == "wrong-sums" else b"list")
                    if kind == "extra":
                        package.writestr("extra", b"file")
                expected = {"runtime/host": hashlib.sha256(b"host").hexdigest()}
                if kind == "valid":
                    qa.check_zip(path, expected, b"list")
                    with zipfile.ZipFile(path) as package:
                        self.assertEqual(package.getinfo("runtime/host").external_attr >> 16,
                                         stat.S_IFREG | 0o700)
                else:
                    with self.subTest(kind=kind), self.assertRaises(ValueError):
                        qa.check_zip(path, expected, b"list")


class DamageControls(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.stage = self.root / "stage"
        self.stage.mkdir(mode=0o700)
        self.source = self.root / "installed"
        self.source.write_bytes(bytes(range(256)) * 4)
        self.source.chmod(0o700)
        self.metadata = file_record(self.source)

    def test_faults_touch_only_unpublished_copy_and_restore_exact_bytes(self):
        original = self.stage / "item"
        tree.copy_file(self.source, original, self.metadata, True)
        for fault in ("symlink", "hardlink", "missing", "changed", "machine"):
            with self.subTest(fault=fault), tree.fault(self.stage, "item", fault):
                self.assertEqual(file_record(self.source), self.metadata)
                if fault in ("changed", "machine"):
                    self.assertNotEqual(file_record(original), self.metadata)
                else:
                    with self.assertRaises((FileNotFoundError, ValueError)):
                        file_record(original)
            self.assertEqual(file_record(original), self.metadata)
            self.assertEqual(stat.S_IMODE(original.stat().st_mode), 0o500)


if __name__ == "__main__":
    unittest.main()
