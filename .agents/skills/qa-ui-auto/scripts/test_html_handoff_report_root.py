"""Exercise the CLI's *relative* native case directory, not just absolute tmp_path helpers."""
from contextlib import chdir
import os
from pathlib import Path
import platform
import shutil
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from test_html_system_handoff import log_phase, make
from qa_ui_auto import html_handoff_receiver as receiver, html_system_observation as obs
from qa_ui_auto.fixtures import html_system_handoff as fixture
from qa_ui_auto.native_steps import NativeStepContext, run_native_step
from qa_ui_auto.steps import StepError
from tauri_webdriver import native_isolation_env


@unittest.skipUnless(platform.system() == "Linux" and shutil.which("gio"), "isolated Linux GIO fixture")
class NativeReportRootTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.enterContext(chdir(Path(temp.name).resolve()))
        root = Path("reports/run-a")
        root.mkdir(parents=True)
        self.fc = make(root)
        assert not self.fc.case_dir.is_absolute()
        env = native_isolation_env(root.resolve())
        self.enterContext(patch.dict(os.environ, {**env, "TAOMNI_QA_SYSTEM_URL_LOG": ""}))
        fixture.setup(self.fc)
        self.addCleanup(fixture.teardown, self.fc)
        data = Path(env["NEWMOB_DATA_DIR"]) / "com.taomni.app.qa" / "logs"
        data.mkdir(parents=True)
        self.log = data / "test.log"
        self.log.write_text(log_phase("ready"))
        self.ctx = NativeStepContext(None, self.fc.case_dir, self.fc.cfg, fixture_context=self.fc)
        self.receipt = self.fc.case_dir / receiver.NAME

    def observe(self, phase):
        return run_native_step(self.ctx, "assert_html_system_handoff", phase)

    def test_original_record_is_seen_from_cli_relative_workdir_at_both_observations(self):
        self.assertEqual(self.receipt.read_bytes(), b"ready\n")
        self.observe("cancelled")
        # The independent GIO integration test exercises real dispatch. Neither this read nor
        # the logger alone is sufficient here: add the original recipient's event separately.
        phases = ("ready", "requested-original", "platform-accepted")
        self.log.write_text("".join(map(log_phase, phases)))
        with patch.object(obs.time, "monotonic", side_effect=[0, 6]), self.assertRaises(StepError):
            self.observe("confirmed")
        self.assertEqual(receiver.receive(self.receipt.absolute(), receiver.ORIGINAL), 0)
        self.observe("confirmed")

    def test_wrong_existing_report_with_same_case_name_is_not_the_fixture_owner(self):
        other = Path("reports/run-b") / receiver.CASE
        other.mkdir(parents=True)
        (other / receiver.NAME).write_bytes(b"ready\n")
        self.ctx.case_dir = other.absolute()
        with self.assertRaises(StepError):
            self.observe("cancelled")
        self.assertFalse((other / "html-system-handoff.jsonl").exists())

    def test_even_matching_content_in_a_new_record_is_not_the_created_receipt(self):
        self.receipt.rename(self.receipt.with_suffix(".old"))
        self.receipt.write_bytes(b"ready\n")
        self.ctx.case_dir = self.fc.case_dir.absolute()
        with self.assertRaises(StepError):
            self.observe("cancelled")

    def test_teardown_closes_the_read_only_observer_without_erasing_evidence(self):
        observer = self.fc.html_handoff_record
        fixture.teardown(self.fc)
        self.assertTrue(observer.stream.closed)
        self.assertIsNone(self.fc.html_handoff_record)
        self.assertEqual(self.receipt.read_bytes(), b"ready\n")
        with self.assertRaises(StepError):
            self.observe("cancelled")

    def test_missing_or_oversized_receipt_cannot_prove_a_negative(self):
        self.ctx.case_dir = self.fc.case_dir.absolute()
        self.receipt.write_bytes(b"x"*129)
        with self.assertRaises(StepError):
            self.observe("cancelled")
        self.receipt.unlink()
        with self.assertRaises(StepError):
            self.observe("cancelled")
