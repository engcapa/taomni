"""Materialization cannot change the signed version or a previous instance."""
from pathlib import Path
import os
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch

from candidate import EXE, identity
from fault_matrix import junction, wrong_machine
from runtime_tree import compact_tree, copy_runtime, retire_compact, verify_for_launch
from package_qa import Package


class MaterializationTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.source = root / "versions/1/runtime"
        self.base = root / "runtime"
        self.source.mkdir(parents=True)
        self.base.mkdir()
        self.old = self.base / "previous"
        self.old.mkdir()
        (self.old / "sentinel").write_bytes(b"previous")
        self.exe = self.source / EXE
        image = bytearray(384)
        image[:2] = b"MZ"
        struct.pack_into("<I", image, 60, 128)
        struct.pack_into("<4sH", image, 128, b"PE\0\0", 0x8664)
        struct.pack_into("<HHH", image, 148, 224, 2, 0x20B)
        struct.pack_into("<H", image, 220, 2)
        self.exe.write_bytes(image)
        self.entries = {EXE: identity(self.exe)}

    def tearDown(self):
        self.assertEqual((self.old / "sentinel").read_bytes(), b"previous")
        self.assertFalse(list(self.base.glob(".partial-*")))

    def copy(self):
        return copy_runtime(self.source, self.base, "next", self.entries)

    def test_compact_runtime_binds_owner_and_archive_and_never_removes_a_neighbor(self):
        owner = self.base / ("TaomniCefQA-" + "a" * 32)
        owner.mkdir()
        package = Package(owner, "public", "b" * 64, {})
        code = compact_tree(package)
        self.assertEqual(code, owner / ("g-" + "b" * 12))
        for sibling in (self.old, owner / ("g-" + "c" * 12), owner / "g-abc"):
            sibling.mkdir(exist_ok=True)
            with self.assertRaisesRegex(ValueError, "unexpected executable root"):
                verify_for_launch(package, sibling)
            with self.assertRaisesRegex(ValueError, "unexpected compact"):
                retire_compact(package, sibling)
            self.assertTrue(sibling.is_dir())
        with self.assertRaisesRegex(ValueError, "unbound"):
            compact_tree(Package(self.old, "public", "b" * 64, {}))
        with self.assertRaisesRegex(ValueError, "unbound"):
            compact_tree(Package(owner, "public", "../unbound", {}))

    def test_diagnostic_writes_never_enter_the_signed_directory(self):
        active = self.copy()
        (active / "debug.log").write_text("bootstrap failure", "utf-8")
        self.assertEqual(identity(self.exe), self.entries[EXE])
        self.assertEqual(list(self.source.iterdir()), [self.exe])
        with self.assertRaisesRegex(ValueError, "target exists"):
            self.copy()

    def test_faults_before_publication(self):
        with patch("runtime_tree.shutil.disk_usage") as usage:
            usage.return_value.free = 1
            with self.assertRaisesRegex(ValueError, "insufficient"):
                self.copy()
        with patch("runtime_tree.shutil.copyfileobj", side_effect=OSError("interrupted copy")):
            with self.assertRaisesRegex(OSError, "interrupted"):
                self.copy()
        self.assertFalse((self.base / "next").exists())

    def test_changed_or_missing_helper_does_not_publish(self):
        self.exe.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            self.copy()
        self.exe.unlink()
        with self.assertRaisesRegex(ValueError, "missing staged"):
            self.copy()
        self.assertFalse((self.base / "next").exists())

    def test_available_bytes_cannot_be_overstated_and_exact_budget_recovers(self):
        required = self.exe.stat().st_size

        def attempt(limit):
            return copy_runtime(self.source, self.base, "next", self.entries, byte_limit=limit)

        with self.assertRaisesRegex(ValueError, "insufficient materialization space"):
            attempt(required - 1)
        with patch("runtime_tree.shutil.disk_usage") as usage:
            usage.return_value.free = required - 1
            with self.assertRaisesRegex(ValueError, "insufficient materialization space"):
                attempt(required * 10)
        self.assertFalse((self.base / "next").exists())
        self.assertEqual(identity(attempt(required) / EXE), self.entries[EXE])

    def test_hard_link_to_the_same_bytes_is_rejected(self):
        link = self.source.parent / "outside"
        os.link(self.exe, link)
        with self.assertRaisesRegex(ValueError, "linked or special file"):
            self.copy()
        self.assertFalse((self.base / "next").exists())
        self.assertEqual(identity(link), self.entries[EXE])
        link.unlink()
        self.copy()

    @unittest.skipUnless(sys.platform == "win32" and sys.version_info >= (3, 12), "Windows junction")
    def test_redirected_locales_directory_is_rejected_before_reading_asset_bytes(self):
        outside = self.source.parent / "outside"
        outside.mkdir()
        asset = outside / "en-US.pak"
        asset.write_bytes(b"locale")
        self.entries["locales/en-US.pak"] = identity(asset)
        link = self.source / "locales"
        junction(outside, link)
        with self.assertRaisesRegex(ValueError, "linked staging entry"):
            self.copy()
        self.assertFalse((self.base / "next").exists())
        self.assertTrue(link.is_junction() and link.resolve() == outside)
        link.rmdir()
        self.assertEqual(asset.read_bytes(), b"locale")
        outside.rename(link)
        self.copy()

    def test_wrong_arch_rejected_even_with_corresponding_digest(self):
        wrong_machine(self.exe)
        self.entries[EXE] = identity(self.exe)
        with self.assertRaisesRegex(ValueError, "not Windows x64"):
            self.copy()

    def test_names_confined_to_version_sibling(self):
        for name in ("..", "previous/child", "path\\name", "D:other", "."):
            with self.subTest(name=name), self.assertRaises(ValueError):
                copy_runtime(self.source, self.base, name, self.entries)


if __name__ == "__main__":
    unittest.main()
