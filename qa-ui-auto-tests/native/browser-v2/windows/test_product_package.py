"""Offline checks for the pinned workbench archive and restored installation."""
import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

from product_package import HOST, PLATFORM, PLUGIN, PROFILE, VERSIONS, snapshot, workbench_manifest
from product_stage import unsigned


class WorkbenchPackageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.output = self.root / "packages"
        self.output.mkdir()
        self.active = self.root / "active.json"
        self.active.write_bytes(b'{"activeVersion":"0.3.0","previousVersion":"0.3.1-qa.1"}')
        self.proofs = {}
        for key, version in VERSIONS.items():
            proof = self.root / "versions" / version / ".taomni-trust/package.taomni-plugin"
            proof.parent.mkdir(parents=True)
            proof.write_bytes(version.encode())
            self.proofs[key] = {"sha256": hashlib.sha256(proof.read_bytes()).hexdigest()}

    def test_workbench_uses_exact_release_permissions_for_both_versions(self):
        for name, version in VERSIONS.items():
            manifest = workbench_manifest(name)
            self.assertEqual(manifest["version"], version)
            self.assertEqual(manifest["permissions"], ["fs.dataDir", "network.egress"])
            self.assertEqual(manifest["entry"]["host"], HOST)
            self.assertEqual(manifest["platforms"], [PLATFORM])
            self.assertEqual(manifest["name"], "Tao Browser (isolated QA)")
        source = json.loads((PLUGIN / "module.json").read_bytes())
        for change in ({"permissions": ["fs.dataDir"]}, {"status": "provisional"},
                       {"permissions": source["permissions"] + ["network.egress"]},
                       {"platforms": [PLATFORM, "linux-x86_64"]}, {"platforms": [PLATFORM]},
                       {"platforms": source["platforms"] + [PLATFORM]}, {"minCoreVersion": "0.6.15"},
                       {"coreApiVersion": "2"}, {"entry": {**source["entry"], "host": "foreign"}}):
            (self.root / "module.json").write_text(json.dumps(source | change), encoding="utf8")
            with patch("product_package.PLUGIN", self.root), self.assertRaises(ValueError):
                workbench_manifest("workbench")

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
