from __future__ import annotations

import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import verify_cef_catalog_windows as catalog


def image(machine=0x8664):
    data = bytearray(256)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 128)
    struct.pack_into("<4sH", data, 128, b"PE\0\0", machine)
    struct.pack_into("<HHH", data, 148, 64, 0x2002, 0x20B)
    return bytes(data)


def entry(data):
    return {"sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data)}


class VendorTreeTests(unittest.TestCase):
    """No executable image is loaded. The publication root is always private."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.stage = self.root / "partial"
        self.stage.mkdir()
        self.target = self.root / "verified"
        self.old = self.root / "old" / "original"
        self.old.parent.mkdir()
        self.old.write_bytes(b"previous")
        self.dll = self.stage / "Release/libcef.dll"
        self.dll.parent.mkdir()
        self.dll.write_bytes(image())
        self.asset = self.stage / "Release/resources.pak"
        self.asset.write_bytes(b"abc")
        self.inventory = {"Release/libcef.dll": entry(image()), "Release/resources.pak": entry(b"abc")}

    def tearDown(self):
        self.assertEqual(self.old.read_bytes(), b"previous")

    def publish(self):
        return catalog.publish_verified(self.stage, self.target, self.inventory)

    def rejected(self, reason):
        with self.assertRaisesRegex(ValueError, reason):
            self.publish()
        self.assertFalse(self.target.exists())
        self.assertTrue(self.stage.is_dir())

    def test_complete_tree_can_be_reopened_and_verified_after_rename(self):
        self.assertEqual(self.publish(), ["Release/libcef.dll"])
        self.assertFalse(self.stage.exists())
        self.assertEqual((self.target / "Release/resources.pak").read_bytes(), b"abc")
        (self.target / "Release/resources.pak").write_bytes(b"xyz")
        with self.assertRaisesRegex(ValueError, "digest"):
            catalog.check_tree(self.target, self.inventory)

    def test_mismatched_machine_is_refused_even_when_digest_matches(self):
        data = image(0xAA64)
        self.dll.write_bytes(data)
        self.inventory["Release/libcef.dll"] = entry(data)
        self.rejected("x86_64")

    def test_non_dll_and_truncated_headers_are_refused(self):
        for data in [b"MZ", image()[:158], image()[:150] + b"\x02\0" + image()[152:]]:
            with self.subTest(length=len(data)):
                self.dll.write_bytes(data)
                self.inventory["Release/libcef.dll"] = entry(data)
                self.rejected("PE|DLL")

    def test_missing_resource_is_refused(self):
        self.asset.unlink()
        self.rejected("missing")

    def test_extra_payload_is_refused(self):
        (self.stage / "Release/other.dll").write_bytes(image())
        self.rejected("unlisted")

    def test_changed_library_is_refused(self):
        self.dll.write_bytes(image()[:-1] + b"x")
        self.rejected("digest")

    def test_hard_link_is_refused_even_with_identical_bytes(self):
        twin = self.root / "twin"
        twin.hardlink_to(self.asset)
        self.rejected("linked")
        self.assertEqual(twin.read_bytes(), b"abc")

    def test_existing_version_is_not_replaced(self):
        self.target.mkdir()
        (self.target / "preserve").write_bytes(b"prior")
        with self.assertRaisesRegex(ValueError, "exists"):
            self.publish()
        self.assertEqual((self.target / "preserve").read_bytes(), b"prior")

    def test_insufficient_space_is_detected_before_materialization(self):
        with patch.object(catalog.shutil, "disk_usage") as usage:
            usage.return_value.free = 1
            with self.assertRaisesRegex(ValueError, "disk space"):
                catalog.materialize(self.root, self.stage, self.inventory)
        self.assertEqual(self.asset.read_bytes(), b"abc")

    def test_failed_rename_leaves_no_published_tree(self):
        with patch.object(Path, "rename", side_effect=PermissionError):
            with self.assertRaises(PermissionError):
                self.publish()
        self.assertFalse(self.target.exists())
        self.assertTrue(self.stage.is_dir())
