"""Publication invariants over isolated synthetic files."""
from __future__ import annotations

import os
from pathlib import Path
import stat
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from build_candidate import file_record
import publication as tree


class Materialization(unittest.TestCase):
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

    def test_read_only_or_noexec_after_preflight_never_opens_the_destination(self):
        self.assertEqual(tree.budget(self.stage, {"host": self.metadata}), self.metadata["bytes"])
        for flag, reason in ((os.ST_RDONLY, "read-only"), (os.ST_NOEXEC, "noexec")):
            with self.subTest(reason), patch.object(tree.os, "fstatvfs") as mount:
                mount.return_value.f_flag = flag
                with self.assertRaisesRegex(ValueError, reason):
                    tree.copy_file(self.source, self.stage / "host", self.metadata, True)
                with self.assertRaisesRegex(ValueError, reason):
                    tree.publish(self.stage, self.root / "published")
                self.assertEqual(list(self.stage.iterdir()), [])
                self.assertFalse((self.root / "published").exists())

    def test_copy_is_private_fresh_and_not_a_hardlink(self):
        target = self.stage / "host"
        tree.copy_file(self.source, target, self.metadata, True)
        self.assertNotEqual(target.stat().st_ino, self.source.stat().st_ino)
        self.assertEqual(file_record(target), self.metadata)
        self.assertEqual(stat.S_IMODE(target.stat().st_mode), 0o500)
        with self.assertRaises(FileExistsError):
            tree.copy_file(self.source, target, self.metadata, True)
        self.source.chmod(0o755)
        with self.assertRaises(ValueError):
            tree.copy_file(self.source, self.stage / "another", self.metadata, True)

    def test_tampering_and_redirected_source_do_not_pass(self):
        self.source.write_bytes(b"0" * 1024)
        with self.assertRaisesRegex(ValueError, "differs"):
            tree.copy_file(self.source, self.stage / "bad", self.metadata, True)
        link = self.root / "alias"
        link.symlink_to(self.source)
        with self.assertRaisesRegex(ValueError, "single-link"):
            tree.copy_file(link, self.stage / "alias", self.metadata, True)
        os.link(self.source, self.root / "other")
        with self.assertRaisesRegex(ValueError, "single-link"):
            tree.copy_file(self.source, self.stage / "link", self.metadata, True)

    def test_noreplace_is_atomic_including_an_existing_empty_directory(self):
        published = self.root / "live"
        published.mkdir()
        before = published.stat()
        with self.assertRaises(FileExistsError):
            tree.publish(self.stage, published)
        self.assertTrue(self.stage.exists())
        self.assertTrue(os.path.samestat(before, published.stat()))
        published.rmdir()
        tree.publish(self.stage, published)
        self.assertFalse(self.stage.exists())
        self.assertTrue(published.is_dir())
        self.assertEqual(tree.budget(published, {"item": self.metadata}, 1024), 1024)
        with self.assertRaisesRegex(ValueError, "quota"):
            tree.budget(published, {"item": self.metadata}, 1023)

    def test_never_publish_through_a_link_or_over_a_dangling_target(self):
        redirected = self.root / "redirected"
        redirected.symlink_to(self.stage, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "private"):
            tree.copy_file(self.source, redirected / "file", self.metadata, True)
        self.assertFalse((self.stage / "file").exists())
        target = self.root / "published"
        with self.assertRaisesRegex(ValueError, "private"):
            tree.publish(redirected, target)
        target.symlink_to(self.root / "not-present")
        with self.assertRaises(FileExistsError):
            tree.publish(self.stage, target)
        self.assertTrue(target.is_symlink())
        self.assertTrue(self.stage.is_dir())

    def test_parent_is_private_and_both_directories_are_siblings(self):
        self.stage.chmod(0o755)
        with self.assertRaisesRegex(ValueError, "private"):
            tree.copy_file(self.source, self.stage / "host", self.metadata, True)
        with self.assertRaisesRegex(ValueError, "private"):
            tree.publish(self.stage, self.root / "target")
        self.stage.chmod(0o700)
        with self.assertRaisesRegex(ValueError, "not local"):
            tree.publish(self.stage, self.stage / "target")
        self.assertEqual(list(self.stage.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
