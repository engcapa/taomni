"""Materialization cannot change the signed version or a previous instance."""
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

from candidate import EXE, identity
from runtime_tree import copy_runtime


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

    def test_wrong_arch_rejected_even_with_corresponding_digest(self):
        with self.exe.open("r+b") as image:
            image.seek(132)
            image.write(struct.pack("<H", 0xAA64))
        self.entries[EXE] = identity(self.exe)
        with self.assertRaisesRegex(ValueError, "not Windows x64"):
            self.copy()

    def test_names_confined_to_version_sibling(self):
        for name in ("..", "previous/child", "path\\name", "D:other", "."):
            with self.subTest(name=name), self.assertRaises(ValueError):
                copy_runtime(self.source, self.base, name, self.entries)


if __name__ == "__main__":
    unittest.main()
