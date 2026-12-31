"""Offline checks for the pinned workbench archive and restored installation."""
import hashlib
from pathlib import Path
import struct
import tempfile
import unittest

from product_package import PROFILE, VERSIONS, snapshot
from product_stage import unsigned


class WorkbenchPackageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.output = self.root / "packages"
        self.output.mkdir()
        self.active = self.root / "active.json"
        self.active.write_bytes(b'{"activeVersion":"0.1.0","previousVersion":"0.1.1-qa.1"}')
        self.proofs = {}
        for key, version in VERSIONS.items():
            proof = self.root / "versions" / version / ".taomni-trust/package.taomni-plugin"
            proof.parent.mkdir(parents=True)
            proof.write_bytes(version.encode())
            self.proofs[key] = {"sha256": hashlib.sha256(proof.read_bytes()).hexdigest()}

    def test_snapshot_preserves_both_activation_proofs_and_omits_user_data(self):
        (self.root / "data").mkdir()
        (self.root / "data/qa-retained").write_bytes(b"retained")
        snapshot(self.output, self.active, self.proofs)
        module = self.output / "installed" / PROFILE / "plugins/tao-browser"
        self.assertEqual((module / "active.json").read_bytes(), self.active.read_bytes())
        self.assertEqual({p.name for p in (module / "versions").iterdir()}, set(VERSIONS.values()))
        self.assertFalse((module / "data").exists())
        with self.assertRaises(ValueError):
            snapshot(self.output, self.active, self.proofs)

    def test_changed_proof_never_becomes_an_installation(self):
        self.proofs["upgrade"]["sha256"] = "0" * 64
        with self.assertRaises(ValueError):
            snapshot(self.output, self.active, self.proofs)
        self.assertFalse((self.output / "installed").exists())

    def test_signed_or_non_x64_project_binary_is_rejected(self):
        path = self.root / "sample"
        data = bytearray(512)
        data[:2] = b"MZ"
        struct.pack_into("<I", data, 60, 128)
        struct.pack_into("<4sH", data, 128, b"PE\0\0", 0x8664)
        struct.pack_into("<H", data, 128 + 24, 0x20B)
        path.write_bytes(data)
        unsigned(path)
        for machine, offset, size in [(0x8664, 384, 128), (0x14C, 0, 0), (0x8664, 0, 96)]:
            struct.pack_into("<H", data, 132, machine)
            struct.pack_into("<II", data, 128 + 24 + 112 + 32, offset, size)
            path.write_bytes(data)
            with self.assertRaises(ValueError):
                unsigned(path)
