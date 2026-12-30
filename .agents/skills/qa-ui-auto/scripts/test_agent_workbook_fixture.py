"""Contract checks for the pinned sample. No WebView or app is launched."""
import hashlib
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from native_build import QA_APP_ID
from qa_ui_auto.fixtures import agent_owner_workbook as workbook


class WorkbookSelectionFixtureTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.ctx = SimpleNamespace(
            case_id=workbook.CASE, cfg={"app": {"mode": "native"}},
            report_root=self.root, values={},
        )
        self.path = self.root / "native-appcache" / QA_APP_ID / "agent-owner-workbook" / "quarterly.xlsx"

    def test_browser_does_not_install_an_os_selection(self):
        self.ctx.cfg["app"]["mode"] = "browser"
        workbook.setup(self.ctx)
        self.assertEqual(self.ctx.values["agent_workbook_digest"], workbook.DIGEST)
        self.assertEqual(list(self.root.iterdir()), [])
        workbook.teardown(self.ctx)

    def test_each_native_root_gets_only_the_pinned_sample(self):
        for platform in ("Linux", "Darwin", "Windows"):
            with self.subTest(platform=platform), patch("tauri_webdriver.platform.system", return_value=platform):
                workbook.setup(self.ctx)
                self.assertEqual(list(self.path.parent.iterdir()), [self.path])
                self.assertEqual(self.path.stat().st_size, 7115)
                self.assertEqual(hashlib.sha256(self.path.read_bytes()).hexdigest(), workbook.DIGEST)
                workbook.teardown(self.ctx)
                self.assertFalse(self.path.parent.exists())

    def test_same_bytes_on_a_replaced_file_are_never_removed(self):
        workbook.setup(self.ctx)
        aside = self.path.with_name("original.xlsx")
        self.path.rename(aside)
        self.path.write_bytes(aside.read_bytes())
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            workbook.teardown(self.ctx)
        self.assertTrue(self.path.is_file())
        self.assertTrue(aside.is_file())

    def test_foreign_case_and_preexisting_folder_cannot_supply_the_sample(self):
        self.ctx.case_id = "TC-OTHER-000"
        with self.assertRaisesRegex(RuntimeError, workbook.CASE):
            workbook.setup(self.ctx)
        self.ctx.case_id = workbook.CASE
        self.path.parent.mkdir(parents=True)
        self.path.write_bytes(b"foreign")
        with self.assertRaises(FileExistsError):
            workbook.setup(self.ctx)
        workbook.teardown(self.ctx)
        self.assertEqual(self.path.read_bytes(), b"foreign")


if __name__ == "__main__":
    unittest.main()
