"""Check ZIP member extraction against a controlled temp, never arbitrary paths."""
import hashlib
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock
from zipfile import ZipFile

from qa_ui_auto import file_open_observation as oracle
from qa_ui_auto.fixtures import file_open_files
from qa_ui_auto.steps import StepError

CASE = "TC-BV2-OFFLINE-TEMP-001"
SELECTOR = '[data-testid="html-preview"][data-local-source="remote-temp"]'


class ArchiveCopyTests(unittest.TestCase):
    def setUp(self):
        report = TemporaryDirectory()
        self.addCleanup(report.cleanup)
        base = Path(report.name)
        self.ctx = SimpleNamespace(cfg={"app": {"mode": "native"}}, values={}, report_root=base,
                                   case_dir=base / CASE, case_id=CASE, worker_id=0, session=Mock())
        file_open_files.setup(self.ctx)
        self.addCleanup(file_open_files.teardown, self.ctx)
        self.root = Path(self.ctx.values["file_open_root"])
        self.data = (self.root / "reports.zip").read_bytes()
        self.args = {"selector": SELECTOR, "remember": "copy",
                     "sha256": self.ctx.values["file_open_zip_member_sha"], "timeout_sec": 0}

    def test_native_copy_only_with_an_independently_observed_temp_directory(self):
        self.assertEqual(hashlib.sha256(self.data).hexdigest(), self.ctx.values["file_open_zip_sha"])
        with ZipFile(BytesIO(self.data)) as archive:
            self.assertEqual(archive.namelist(), ["review/static.htm", "review/sibling.png"])
            html = archive.read("review/static.htm")
            self.assertIn(b'src="sibling.png"', html)
        with TemporaryDirectory(prefix="taomni-viewer-") as folder:
            path = Path(folder) / "static.htm"
            path.write_bytes(html)
            self.ctx.session.execute.return_value = [str(path)]
            sibling = path.with_name("sibling.png")
            sibling.write_bytes(b"unexpected")
            with self.assertRaisesRegex(StepError, "unexpected archive siblings"):
                oracle.native(self.ctx, self.args)
            self.assertEqual(self.ctx._file_open_paths, {})
            sibling.unlink()
            with self.assertRaisesRegex(StepError, "differ"):
                oracle.native(self.ctx, {**self.args, "sha256": "0" * 64})
            self.assertEqual(self.ctx._file_open_paths, {})
            oracle.native(self.ctx, self.args)
            self.assertIn("data-local-path", self.ctx.session.execute.call_args.args[0])
            self.assertEqual(self.ctx._file_open_paths["copy"], str(path))
        oracle.native(self.ctx, {"remember": "copy", "absent": True, "timeout_sec": 0})

    def test_fixture_root_is_not_a_temp_copy_and_vfs_cannot_substitute_a_sibling(self):
        self.ctx.session.execute.return_value = [str(self.root / "static.htm")]
        with self.assertRaisesRegex(StepError, "expected the observed HTML archive copy"):
            oracle.native(self.ctx, self.args)
        fixture = self.ctx.case_dir / "file-open-fixture.json"
        fixture.write_text(json.dumps({"schema": "qa.file-open-fixture.v1", "mode": "browser",
                                       "root": "/preview/file-open-aabbccdd11"}), encoding="utf8")
        self.ctx.page = Mock()
        locator = self.ctx.page.locator.return_value
        locator.evaluate_all.return_value = ["/preview/.viewer-temp/sub/../static.htm"]
        with self.assertRaisesRegex(StepError, "expected the observed VFS"):
            oracle.run(self.ctx, self.args, mode="browser")
        self.ctx.page.evaluate.assert_not_called()
        locator.evaluate_all.return_value = ["/preview/.viewer-temp/12345678-1234-1234-1234-123456789abc/static.htm"]
        self.ctx.page.evaluate.return_value = False
        with self.assertRaisesRegex(StepError, "unexpected archive siblings"):
            oracle.run(self.ctx, self.args, mode="browser")
