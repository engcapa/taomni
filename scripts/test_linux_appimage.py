import hashlib
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import tempfile
import unittest

from linux_appimage import inventory, repack, squashfs_offset


class RuntimeBoundaryTests(unittest.TestCase):
    def test_rejects_non_elf_and_truncated_payloads(self):
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "sample.AppImage"
            image.write_bytes(b"not a runtime")
            with self.assertRaisesRegex(ValueError, "ELF"):
                squashfs_offset(image)
            image.write_bytes(b"\x7fELF" + b"\0" * 64 + b"hsqs")
            with self.assertRaisesRegex(ValueError, "bounded"):
                squashfs_offset(image)


@unittest.skipUnless(shutil.which("unsquashfs") and shutil.which("mksquashfs"), "SquashFS tools required")
class RepackTests(unittest.TestCase):
    def fixture(self, directory):
        root = Path(directory) / "tree"
        binary = root / "usr/bin/taomni"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"independent fixture bytes\n" * 1000)
        binary.chmod(0o755)
        (root / "Upper.txt").write_bytes(b"upper")
        (root / "upper.txt").write_bytes(b"lower")
        (root / "shortcut").symlink_to("usr/bin/taomni")
        payload = Path(directory) / "fixture.squashfs"
        subprocess.run(["mksquashfs", str(root), str(payload), "-noappend", "-processors", "1", "-no-progress"],
                       check=True, stdout=subprocess.DEVNULL)
        image = Path(directory) / "sample.AppImage"
        prefix = b"\x7fELF" + b"independent runtime fixture" + b"\0" * 2048
        image.write_bytes(prefix + payload.read_bytes())
        image.chmod(0o755)
        return image, prefix

    def test_preserves_runtime_case_sensitive_files_modes_and_symlinks(self):
        with tempfile.TemporaryDirectory() as directory:
            image, prefix = self.fixture(directory)
            result = repack(image)
            self.assertTrue(result["payloadUnchanged"])
            self.assertEqual(image.read_bytes()[:len(prefix)], prefix)
            self.assertEqual(result["sha256"], hashlib.sha256(image.read_bytes()).hexdigest())
            self.assertEqual(stat.S_IMODE(image.stat().st_mode), 0o755)
            self.assertEqual(result["compression"], "xz")

    def test_oversize_repack_does_not_replace_the_original(self):
        with tempfile.TemporaryDirectory() as directory:
            image, prefix = self.fixture(directory)
            original = image.read_bytes()
            with self.assertRaisesRegex(ValueError, "limit"):
                repack(image, limit=len(prefix))
            self.assertEqual(image.read_bytes(), original)
            self.assertFalse(list(image.parent.glob("taomni-appimage-*")))
