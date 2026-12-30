"""DOCX selection remains independent of the pre-existing workbook sample."""
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from native_build import QA_APP_ID
from qa_ui_auto.fixtures import agent_owner_workbook as fixture


class WordTableFixtureTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.ctx = SimpleNamespace(
            case_id=fixture.WORD_CASE, cfg={"app": {"mode": "native"}},
            report_root=self.root, values={},
        )
        self.cache = self.root / "native-appcache" / QA_APP_ID
        self.path = self.cache / "agent-owner-word-table" / "planning-notes.docx"

    def test_browser_never_creates_a_source_selection(self):
        self.ctx.cfg["app"]["mode"] = "browser"
        fixture.setup(self.ctx)
        self.assertEqual(self.ctx.values, {"agent_word_table_digest": fixture.WORD_DIGEST})
        self.assertEqual(list(self.root.iterdir()), [])
        fixture.teardown(self.ctx)

    def test_only_docx_is_selected_and_released_on_all_three_platforms(self):
        for system in ("Linux", "Darwin", "Windows"):
            with self.subTest(system=system), patch("tauri_webdriver.platform.system", return_value=system):
                fixture.setup(self.ctx)
                self.assertEqual(self.path.stat().st_size, 37997)
                self.assertEqual(list(self.path.parent.iterdir()), [self.path])
                self.assertFalse((self.cache / "agent-owner-workbook").exists())
                fixture.teardown(self.ctx)
                self.assertFalse(self.path.parent.exists())

    def test_never_remove_after_source_replacement_or_cross_case_teardown(self):
        fixture.setup(self.ctx)
        self.ctx.case_id = fixture.CASE
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            fixture.teardown(self.ctx)
        self.ctx.case_id = fixture.WORD_CASE
        prior = self.path.with_name("old.docx")
        self.path.rename(prior)
        self.path.write_bytes(prior.read_bytes())
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            fixture.teardown(self.ctx)
        self.assertTrue(self.path.exists())
        self.assertTrue(prior.exists())

    def test_preexisting_file_is_never_used_or_replaced(self):
        self.path.parent.mkdir(parents=True)
        self.path.write_bytes(b"untouched")
        with self.assertRaises(FileExistsError):
            fixture.setup(self.ctx)
        fixture.teardown(self.ctx)
        self.assertEqual(self.path.read_bytes(), b"untouched")
