"""The old-profile observation records no cleartext history or key material."""
from contextlib import chdir
import json
from pathlib import Path
import sqlite3
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

from qa_ui_auto import browser_upgrade_observation as observation
from qa_ui_auto.fixtures import browser_v0613
from qa_ui_auto.fixtures.browser_v0613 import CASE, PROJECT, WRITER, requests, retained
from qa_ui_auto.steps import StepError


class UpgradeEvidence(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.data = Path(temp.name).resolve()
        self.private = self.data / "browser/private"
        self.private.mkdir(parents=True)
        self.key = self.private / "key"
        self.key.write_bytes(b"do-not-log-this-value")
        self.db = self.private / "browsing.sqlite"
        self.sql("CREATE TABLE history(seq, id, url_enc, title_enc, site_hash, visited_at);"
                 "INSERT INTO history VALUES(1,'id','sensitive-url','sensitive-title','hash',123);")
        self.log = self.data / "browser-site.jsonl"
        self.log.write_text("".join(json.dumps(
            {"event": "request", "method": "GET", "role": "origin", "path": path}
        ) + "\n" for path in ["/one", "/icons/one.png"]), encoding="utf8")
        self.ctx = SimpleNamespace(
            fixture_context=SimpleNamespace(case_id=CASE, case_dir=self.data, browser_upgrade={
                "requests": requests(self.data), "retained": retained(self.data)}),
            case_dir=self.data, session=object(),
        )

    def sql(self, command):
        db = sqlite3.connect(self.db)
        try:
            db.executescript(command)
            db.commit()
        finally:
            db.close()

    def check(self, phase="startup", registry=None):
        with patch.object(observation, "isolated_data_root", return_value=self.data), \
                patch.object(observation, "invoke", return_value=registry or {"value": []}):
            observation.run(self.ctx, phase)
        return (self.data / f"upgrade-{phase}.json").read_text(encoding="utf8")

    def test_stalled_historical_writer_stops_only_its_own_driver_tree(self):
        child = MagicMock(pid=172, returncode=None)
        child.communicate.side_effect = subprocess.TimeoutExpired("writer", 240)
        child.poll.side_effect = [None, 1]
        with patch.object(browser_v0613.subprocess, "Popen") as start, \
                patch.object(browser_v0613.subprocess, "run") as stop, \
                patch.dict("os.environ", {"SystemRoot": str(self.data)}):
            start.return_value.__enter__.return_value = child
            with self.assertRaises(subprocess.TimeoutExpired):
                browser_v0613.run_writer(self.data, {}, {}, None)
        self.assertEqual(stop.call_args.args[0][1:], ["/PID", "172", "/T", "/F"])
        child.kill.assert_not_called()

    def test_writer_belongs_to_the_current_repository(self):
        self.assertTrue((PROJECT / "AGENTS.md").is_file())
        self.assertTrue(WRITER.is_file())
        self.assertEqual(WRITER.resolve(), WRITER)

    def test_only_redacted_history_and_key_evidence_leave_the_oracle(self):
        for phase in ["startup", "restart"]:
            raw = self.check(phase)
            self.assertTrue(json.loads(raw)["passed"])
            self.assertNotIn("sensitive", raw)
            self.assertNotIn("do-not-log", raw)
            self.assertNotIn(str(self.data), raw)

    def test_relative_runner_output_matches_only_its_original_fixture_directory(self):
        with chdir(self.data.parent):
            self.ctx.case_dir = Path(self.data.name)
            self.assertTrue(json.loads(self.check())["passed"])
            self.ctx.case_dir = self.ctx.case_dir / "other"
            with self.assertRaisesRegex(StepError, "report directory"):
                self.check()

    def test_a_different_case_or_phase_cannot_run_the_probe(self):
        with self.assertRaises(StepError):
            self.check("arbitrary")
        self.ctx.fixture_context.case_id = "another"
        with self.assertRaises(StepError):
            self.check()

    def test_replaced_history_and_mutated_key_are_independent_failures(self):
        self.sql("UPDATE history SET visited_at=999")
        with self.assertRaisesRegex(StepError, "history"):
            self.check()
        self.sql("UPDATE history SET visited_at=123")
        self.key.write_bytes(b"changed")
        with self.assertRaisesRegex(StepError, "history"):
            self.check()
        self.key.unlink()
        with self.assertRaisesRegex(RuntimeError, "missing"):
            self.check()

    def test_the_same_number_of_changed_records_and_an_extra_request_both_fail(self):
        text = self.log.read_text(encoding="utf-8")
        self.log.write_text(text.replace("GET", "POST"), encoding="utf-8")
        with self.assertRaisesRegex(RuntimeError, "page and icon"):
            self.check()
        self.log.write_text(text + '{"event":"request","path":"/unexpected"}\n', encoding="utf-8")
        with self.assertRaisesRegex(StepError, "replayed"):
            self.check()

    def test_missing_registry_answer_and_even_an_empty_plugin_directory_are_rejected(self):
        for result in [{"error": "failure"}, {"value": [{}]}, {"value": None}]:
            with self.assertRaisesRegex(StepError, "module"):
                self.check(registry=result)
        (self.data / "plugins/tao-browser").mkdir(parents=True)
        with self.assertRaisesRegex(StepError, "module"):
            self.check()

    def test_redirected_historical_inputs_are_rejected(self):
        alias = self.data / "alias"
        alias.hardlink_to(self.key)
        with self.assertRaisesRegex(RuntimeError, "hard link"):
            self.check()
