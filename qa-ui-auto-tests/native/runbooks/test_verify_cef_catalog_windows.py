"""Synthetic staging checks. No installed SDK or runtime is required."""
from __future__ import annotations

import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import verify_cef_catalog_windows as catalog
from verify_cef_windows import Pin


class CatalogStagingTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.stage = self.root / "stage"
        self.stage.mkdir()
        self.archive = self.root / "synthetic.tar"
        self.item = "Release/resources.pak"
        self.payload = b"fixture bytes only"
        self.inventory = {
            self.item: {"bytes": len(self.payload), "sha256": hashlib.sha256(self.payload).hexdigest()},
        }
        with tarfile.open(self.archive, mode="w") as output:
            record = tarfile.TarInfo(self.item)
            record.size = len(self.payload)
            output.addfile(record, io.BytesIO(self.payload))
        pin = Pin(self.archive.name, self.archive.stat().st_size, catalog.file_digest(self.archive), "")
        override = patch.dict(catalog.PINS, {"signed": pin})
        override.start()
        self.addCleanup(override.stop)

    def stage_files(self):
        catalog.materialize(self.root, self.stage, self.inventory)

    def test_materializes_only_the_expected_bytes(self):
        self.stage_files()
        self.assertEqual((self.stage / self.item).read_bytes(), self.payload)
        self.assertIn(self.item, self.inventory)

    def test_changed_archive_is_refused_before_staging(self):
        self.archive.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "archive changed"):
            self.stage_files()
        self.assertEqual(list(self.stage.iterdir()), [])

    def test_unlisted_and_incomplete_inventories_are_rejected(self):
        with patch.dict(self.inventory, {}, clear=True):
            with self.assertRaisesRegex(ValueError, "unexpected signed member"):
                self.stage_files()
        self.inventory["missing"] = self.inventory[self.item]
        with self.assertRaisesRegex(ValueError, "incomplete staging"):
            self.stage_files()

    def test_existing_files_are_never_overwritten(self):
        target = self.stage / self.item
        target.parent.mkdir()
        target.write_bytes(b"existing")
        with self.assertRaises(FileExistsError):
            self.stage_files()
        self.assertEqual(target.read_bytes(), b"existing")

    def test_member_digest_must_match_even_with_matching_length(self):
        self.inventory[self.item]["sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "staging digest mismatch"):
            self.stage_files()

    def test_sign_tool_is_bound_to_one_explicit_catalog(self):
        tool = self.root / "sdk" / "signtool.exe"
        member = self.stage / self.item
        cat = self.stage / "catalog.cat"
        with patch.object(catalog.subprocess, "run") as run:
            run.return_value.returncode = 1
            self.assertEqual(catalog.check_member(tool, cat, member), 1)
            self.assertEqual(run.call_args.args[0],
                             [str(tool), "verify", "/pa", "/c", str(cat), str(member)])
            self.assertEqual(run.call_args.kwargs["cwd"], tool.parent)
