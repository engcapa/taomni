from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import patch

from native_build import QA_APP_ID
from qa_ui_auto.fixtures import agent_file_pair
from qa_ui_auto.fixtures import agent_owner_workbook as fixture


class FilePairFixtureTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.ctx = SimpleNamespace(case_id="TC-AGENT-330", cfg={"app": {"mode": "native"}},
                                   report_root=self.root, values={})
        self.folder = self.root / "native-appcache" / QA_APP_ID / "agent-owner-file-pair"
        self.first = self.folder / "alpha.csv"
        self.second = self.folder / "beta.csv"

    def test_browser_exposes_neither_file_bytes_nor_paths(self):
        self.ctx.cfg["app"]["mode"] = "browser"
        fixture.setup(self.ctx)
        self.assertEqual(self.ctx.values, {})
        self.assertEqual(list(self.root.iterdir()), [])
        fixture.teardown(self.ctx)

    def test_both_samples_have_the_pinned_size_and_utc_time_on_each_supported_target(self):
        for system in ("Linux", "Darwin", "Windows"):
            with self.subTest(system=system), patch("tauri_webdriver.platform.system", return_value=system):
                fixture.setup(self.ctx)
                self.assertEqual(sorted(self.folder.iterdir()), [self.first, self.second])
                self.assertEqual([self.first.stat().st_size, self.second.stat().st_size], [11, 20])
                self.assertEqual(self.first.stat().st_mtime_ns, 1704067200000000000)
                self.assertEqual(self.second.stat().st_mtime_ns, 1704153600000000000)
                self.assertEqual(self.ctx.values, {})
                fixture.teardown(self.ctx)
                self.assertFalse(self.folder.exists())

    def test_preexisting_files_or_changed_fixture_data_block_setup(self):
        with patch.object(agent_file_pair, "SAMPLES", (("alpha.csv", b"x", 2, 0, "changed"),)):
            with self.assertRaisesRegex(RuntimeError, "Unexpected"):
                fixture.setup(self.ctx)
        self.assertFalse(self.folder.exists())
        self.folder.mkdir(parents=True)
        self.first.write_bytes(b"existing")
        with self.assertRaises(FileExistsError):
            fixture.setup(self.ctx)
        fixture.teardown(self.ctx)
        self.assertEqual(self.first.read_bytes(), b"existing")

    def test_mismatched_case_or_second_member_refuses_any_cleanup(self):
        fixture.setup(self.ctx)
        self.ctx.case_id = fixture.CSV_CASE
        with self.assertRaisesRegex(RuntimeError, "identity"):
            fixture.teardown(self.ctx)
        self.ctx.case_id = agent_file_pair.CASE
        self.second.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "changed"):
            fixture.teardown(self.ctx)
        self.assertEqual(self.first.read_bytes(), agent_file_pair.SAMPLES[0][1])
        self.assertEqual(self.second.read_bytes(), b"changed")

    def test_renamed_parent_and_extra_members_survive_failed_cleanup(self):
        fixture.setup(self.ctx)
        extra = self.folder / "other.csv"
        extra.write_bytes(b"test")
        with self.assertRaisesRegex(RuntimeError, "changed"):
            fixture.teardown(self.ctx)
        self.assertTrue(self.first.exists() and self.second.exists() and extra.exists())
        saved = self.folder.with_name("retained")
        self.folder.rename(saved)
        self.folder.mkdir()
        for path in (self.first, self.second):
            (saved / path.name).rename(path)
        with self.assertRaisesRegex(RuntimeError, "changed"):
            fixture.teardown(self.ctx)
        self.assertTrue(self.first.exists() and self.second.exists())
