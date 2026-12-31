"""Static fixture contract and isolated disposable profile tests for TC-AGENT-316."""
from pathlib import Path
from types import SimpleNamespace
import hashlib
import tempfile
import unittest
from unittest.mock import patch

from native_build import QA_APP_ID
from qa_ui_auto.fixtures import agent_owner_workbook as fixture


class CsvRangeFixtureTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.ctx = SimpleNamespace(case_id=fixture.CSV_CASE, cfg={"app": {"mode": "native"}},
                                   report_root=self.root, values={})
        self.folder = self.root / "native-appcache" / QA_APP_ID / "agent-owner-csv"
        self.path = self.folder / "orchard.csv"

    def test_browser_exposes_only_the_digest_and_never_stages_csv_bytes(self):
        self.ctx.cfg["app"]["mode"] = "browser"
        fixture.setup(self.ctx)
        self.assertEqual(self.ctx.values, {"agent_csv_digest": fixture.CSV_DIGEST})
        self.assertEqual(list(self.root.iterdir()), [])
        fixture.teardown(self.ctx)

    def test_native_uses_the_same_bom_crlf_quotes_and_empty_field_for_all_targets(self):
        expected = fixture.CSV_DATA
        self.assertEqual(len(expected), 108)
        self.assertTrue(expected.startswith(b"\xef\xbb\xbfRegion,"))
        self.assertEqual(expected.count(b"\r\n"), 5)
        self.assertIn(b'North,"Red, blue\r\nPlum",07,\r\n', expected)
        self.assertIn(b'South,"Say ""Hi""",', expected)
        for system in ("Linux", "Darwin", "Windows"):
            with self.subTest(system=system), patch("tauri_webdriver.platform.system", return_value=system):
                fixture.setup(self.ctx)
                self.assertEqual(list(self.folder.iterdir()), [self.path])
                self.assertEqual(self.path.read_bytes(), expected)
                self.assertEqual(hashlib.sha256(expected).hexdigest(), fixture.CSV_DIGEST)
                self.assertEqual(list(self.folder.parent.iterdir()), [self.folder])
                fixture.teardown(self.ctx)
                self.assertFalse(self.folder.exists())

    def test_refuses_a_changed_digest_or_preexisting_sample(self):
        with patch.object(fixture, "CSV_DATA", fixture.CSV_DATA.replace(b"West", b"East")):
            with self.assertRaisesRegex(RuntimeError, "Unexpected"):
                fixture.setup(self.ctx)
        self.assertFalse(self.folder.exists())
        self.folder.mkdir(parents=True)
        self.path.write_bytes(b"existing")
        with self.assertRaises(FileExistsError):
            fixture.setup(self.ctx)
        fixture.teardown(self.ctx)
        self.assertEqual(self.path.read_bytes(), b"existing")

    def test_cannot_cleanup_another_case_an_extra_file_or_replaced_directory(self):
        fixture.setup(self.ctx)
        self.ctx.case_id = fixture.WORD_CASE
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            fixture.teardown(self.ctx)
        self.ctx.case_id = fixture.CSV_CASE
        other = self.folder / "other.csv"
        other.write_bytes(b"unrelated")
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            fixture.teardown(self.ctx)
        self.assertEqual(self.path.read_bytes(), fixture.CSV_DATA)
        self.assertEqual(other.read_bytes(), b"unrelated")
        saved = self.folder.with_name("saved")
        self.folder.rename(saved)
        self.folder.mkdir()
        (saved / self.path.name).rename(self.path)
        with self.assertRaisesRegex(RuntimeError, "unchanged"):
            fixture.teardown(self.ctx)
        self.assertEqual(self.path.read_bytes(), fixture.CSV_DATA)
