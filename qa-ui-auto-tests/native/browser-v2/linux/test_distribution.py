"""Synthetic negative controls for admitting the pinned SDK without running it."""
from __future__ import annotations

import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import tarfile
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import distribution as sdk


class DistributionTests(unittest.TestCase):
    def setUp(self):
        workspace = TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name).resolve()
        self.stage = self.root / "staging"
        self.stage.mkdir()
        self.archive = self.root / "bundle.tar.bz2"

    def pack(self, *rows) -> sdk.Pin:
        with tarfile.open(self.archive, "w:bz2", format=tarfile.PAX_FORMAT) as package:
            for name, kind in rows:
                info = tarfile.TarInfo(name)
                info.type = kind
                info.mode = 0o6755
                if kind == tarfile.REGTYPE:
                    info.size = 4
                elif kind in (tarfile.SYMTYPE, tarfile.LNKTYPE):
                    info.linkname = "../target"
                package.addfile(info, BytesIO(b"test") if info.size else None)
        data = self.archive.read_bytes()
        return sdk.Pin("sdk", len(data), hashlib.sha256(data).hexdigest(), hashlib.sha1(data).hexdigest())

    def test_size_and_both_digests_checked_before_parsing(self):
        pin = self.pack(("sdk/LICENSE.txt", tarfile.REGTYPE))
        for key, value in (("size", pin.size + 1), ("sha256", "a" * 64), ("upstream_sha1", "a" * 40)):
            variant = sdk.Pin(**{**vars(pin), key: value})
            with self.subTest(key=key), patch.object(tarfile, "open") as read, self.assertRaises(ValueError):
                sdk.unpack(self.archive, self.stage, variant)
            read.assert_not_called()
            self.assertFalse(list(self.stage.iterdir()))

    def test_no_permissions_from_archive_are_restored(self):
        pin = self.pack(("sdk", tarfile.DIRTYPE), ("sdk/Release", tarfile.DIRTYPE),
                        ("sdk/Release/chrome-sandbox", tarfile.REGTYPE))
        index = sdk.unpack(self.archive, self.stage, pin)
        path = self.stage / "Release/chrome-sandbox"
        self.assertEqual(index, {"Release/chrome-sandbox": {"bytes": 4, "sha256": sdk.digest(path)}})
        self.assertFalse(path.stat().st_mode & 0o7111)
        sdk.verify_tree(self.stage, index)
        with self.assertRaisesRegex(ValueError, "inventory mismatch"):
            sdk.layout(index)

    def test_reject_redirected_archives_and_nonempty_stages(self):
        pin = self.pack(("sdk/runtime", tarfile.REGTYPE))
        link = self.root / "alias"
        link.symlink_to(self.archive)
        with self.assertRaises(ValueError):
            sdk.unpack(link, self.stage, pin)
        os.link(self.archive, self.root / "alias2")
        with self.assertRaises(ValueError):
            sdk.unpack(self.archive, self.stage, pin)
        (self.root / "alias2").unlink()
        (self.stage / "pre-existing").touch()
        with self.assertRaises(ValueError):
            sdk.unpack(self.archive, self.stage, pin)

    def test_reject_path_changes_links_and_special_members(self):
        for kind in (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.FIFOTYPE, tarfile.CHRTYPE, tarfile.BLKTYPE):
            with self.subTest(kind=kind), self.assertRaises(ValueError):
                sdk.unpack(self.archive, self.stage, self.pack(("sdk/item", kind)))
        for path in ("outside", "/sdk/file", "sdk/../file", "sdk/./file",
                     "sdk//name", "sdk/file ", "sdk/dir\\file", "sdk/dir/\nline"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                sdk.unpack(self.archive, self.stage, self.pack((path, tarfile.REGTYPE)))
        self.assertFalse(list(self.stage.iterdir()))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            pin = self.pack(("sdk/File", tarfile.REGTYPE), ("sdk/file", tarfile.REGTYPE))
            sdk.unpack(self.archive, self.stage, pin)

    def test_cached_index_cannot_replace_the_reviewed_pin(self):
        (self.root / "sdk-files.json").write_text(json.dumps({}), encoding="utf-8")
        with patch.object(sdk, "verify_tree") as verify, self.assertRaisesRegex(ValueError, "inventory"):
            sdk.pinned_sdk(self.root)
        verify.assert_not_called()

    def test_complete_tree_has_no_unexpected_directory_link_or_capability(self):
        path = self.stage / "one"
        path.write_bytes(b"test")
        index = {"one": {"bytes": 4, "sha256": sdk.digest(path)}}
        sdk.verify_tree(self.stage, index)
        unexpected = self.stage / "extras"
        unexpected.mkdir()
        with self.assertRaisesRegex(ValueError, "directory"):
            sdk.verify_tree(self.stage, index)
        unexpected.rmdir()
        with patch.object(sdk.os, "listxattr", return_value=["security.capability"]), \
             self.assertRaisesRegex(ValueError, "privileged"):
            sdk.verify_tree(self.stage, index)
        path.chmod(0o4755)
        with self.assertRaisesRegex(ValueError, "privileged"):
            sdk.verify_tree(self.stage, index)
        path.chmod(0o600)
        path.write_bytes(b"fail")
        with self.assertRaisesRegex(ValueError, "mismatch"):
            sdk.verify_tree(self.stage, index)
        path.unlink()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            sdk.verify_tree(self.stage, index)
        path.symlink_to(self.root)
        with self.assertRaises(ValueError):
            sdk.verify_tree(self.stage, index)


if __name__ == "__main__":
    unittest.main()
