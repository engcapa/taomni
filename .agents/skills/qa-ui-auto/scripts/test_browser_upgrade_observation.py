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
from qa_ui_auto.fixtures import browser_upgrade
from qa_ui_auto.fixtures.browser_upgrade import CASE, PROJECT, WRITER, requests, retained
from qa_ui_auto.steps import StepError


class UpgradeEvidence(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.data = Path(temp.name).resolve()
        system = patch.object(observation.platform, "system", return_value="Windows")
        system.start()
        self.addCleanup(system.stop)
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
                "candidateSha256": "a" * 64, "platform": "Windows", "legacyPolicy": {}, "requests": requests(self.data), "retained": retained(self.data)}),
            case_dir=self.data, session=object(),
        )

    def sql(self, command):
        db = sqlite3.connect(self.db)
        try:
            db.executescript(command)
            db.commit()
        finally:
            db.close()

    def check(self, phase="startup", registry=None, process=None, census="observe_core"):
        process = process or {"pid": 100, "created": 12 if phase == "startup" else 13}
        with patch.object(observation, "isolated_data_root", return_value=self.data), \
                patch.object(observation, census, return_value=process), \
                patch.object(observation, "candidate_policy", return_value={"legacyUnchanged": True}), \
                patch.object(observation, "startup_backup", return_value={"pendingRows": 0}), \
                patch.object(observation, "invoke", return_value=registry or {"value": []}):
            observation.run(self.ctx, phase)
        suffix = "restart-2" if len(self.ctx.fixture_context.browser_upgrade_processes) == 3 else phase
        return (self.data / f"upgrade-{suffix}.json").read_text(encoding="utf8")

    def test_stalled_historical_writer_stops_only_its_own_driver_tree(self):
        child = MagicMock(pid=172, returncode=None)
        child.communicate.side_effect = subprocess.TimeoutExpired("writer", 240)
        child.poll.side_effect = [None, 1]
        with patch.object(browser_upgrade.subprocess, "Popen") as start, \
                patch.object(browser_upgrade.subprocess, "run") as stop, \
                patch.dict("os.environ", {"SystemRoot": str(self.data)}):
            start.return_value.__enter__.return_value = child
            with self.assertRaises(subprocess.TimeoutExpired):
                browser_upgrade.run_writer(self.data, {}, {}, None)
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
            self.assertEqual("backup" in json.loads(raw), phase == "startup")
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

    def test_cannot_substitute_a_linux_writer_or_reuse_its_core_pid(self):
        with patch.object(observation.platform, "system", return_value="Linux"):
            with self.assertRaisesRegex(StepError, "platform changed"):
                self.check()
            self.ctx.fixture_context.browser_upgrade["platform"] = "Linux"
            app = {"pid": 42, "created": "700"}
            evidence = json.loads(self.check(process=app, census="observe_linux_core"))
            self.assertEqual(evidence["platform"], "Linux")
            with self.assertRaisesRegex(StepError, "new Linux process"):
                self.check("restart", process=app, census="observe_linux_core")

    def test_same_windows_process_cannot_count_as_a_restart(self):
        with self.assertRaisesRegex(StepError, "new Windows process"):
            self.check("restart")
        original = {"pid": 50, "created": 77}
        self.check(process=original)
        with self.assertRaisesRegex(StepError, "new Windows process"):
            self.check("restart", process=original)
        # A recycled PID alone cannot identify an old Windows process.
        restarted = json.loads(self.check("restart", process={"pid": 50, "created": 78}))
        self.assertTrue(restarted["passed"])

    def test_repeated_migration_requires_three_owned_processes_and_distinct_receipts(self):
        first = {"pid": 5, "created": 7}
        second = {"pid": 5, "created": 8}
        third = {"pid": 9, "created": 10}
        self.check(process=first)
        one = self.check("restart", process=second)
        with self.assertRaisesRegex(StepError, "new Windows process"):
            self.check("restart", process=first)
        two = self.check("restart", process=third)
        self.assertEqual((self.data / "upgrade-restart.json").read_text("utf8"), one)
        self.assertEqual(json.loads(two)["previousStarts"], 2)
        self.assertEqual(len(list(self.data.glob("upgrade-restart-2-failed-*.json"))), 1)
        with self.assertRaisesRegex(StepError, "sequence"):
            self.check("restart", process={"pid": 11, "created": 12})

    def test_unexpected_report_target_cannot_advance_the_upgrade(self):
        path = self.data / "upgrade-startup.json"
        path.write_bytes(b"previous")
        with self.assertRaisesRegex(StepError, "destination"):
            self.check()
        self.assertEqual(path.read_bytes(), b"previous")
        self.assertFalse(hasattr(self.ctx.fixture_context, "browser_upgrade_processes"))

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

    def prepare_partition(self):
        root = self.data / "browser/identities"
        identity = "idn-" + "3" * 32
        folder = root / identity
        folder.mkdir(parents=True)
        self.private.rename(folder / "private")
        metadata = {"formatVersion": 1, "defaultId": identity,
                    "identities": [{"id": identity, "isDefault": True}]}
        index = root / "directory.json"
        index.write_text(json.dumps(metadata), "utf-8")
        with self.log.open("a", encoding="utf-8") as stream:
            for url in ["/three", "/icons/three.png"]:
                stream.write(json.dumps({"event": "request", "method": "GET",
                                         "role": "origin", "path": url}) + "\n")
        self.ctx.fixture_context.case_id = browser_upgrade.BASELINE
        self.ctx.fixture_context.browser_upgrade = {
            "candidateSha256": "a" * 64, "platform": "Windows", "legacyPolicy": {},
            "retained": retained(self.data, partitioned=True),
            "requests": requests(self.data, partitioned=True),
        }
        return index

    def test_only_the_ordinary_visit_survives_and_no_second_window_is_allowed(self):
        index = self.prepare_partition()
        self.ctx.session = MagicMock()
        self.ctx.session.request.return_value = {
            "main": True, "count": 2, "overlay": True, "hidden": True, "extra": False,
        }
        for phase in ["startup", "restart"]:
            receipt = json.loads(self.check(phase))
            self.assertTrue(receipt["retained"]["privateSessionAbsent"])
            self.assertEqual(receipt["retained"]["historyCount"], 1)
            self.assertEqual(receipt["requests"]["count"], 4)
            self.assertNotIn("idn-", str(receipt))
            self.assertNotIn("/three", str(receipt))
        baseline = self.ctx.session.request.return_value
        for invalid in ({"extra": True}, {"count": 3}, {"hidden": False}, {"main": False}):
            self.ctx.session.request.return_value = {**baseline, **invalid}
            with self.assertRaisesRegex(StepError, "window"):
                self.check()
        self.ctx.session.request.return_value = baseline
        index.write_text(index.read_text(encoding="utf-8") + "\n", "utf-8")
        with self.assertRaisesRegex(StepError, "history"):
            self.check()

    def test_even_an_empty_private_partition_or_malformed_owner_is_rejected(self):
        index = self.prepare_partition()
        residue = self.data / "browser/private-sessions/priv-old"
        residue.mkdir(parents=True)
        with self.assertRaisesRegex(RuntimeError, "private session"):
            self.check("restart")
        self.assertTrue(residue.exists())
        residue.rmdir()
        state = json.loads(index.read_bytes())
        state["defaultId"] = "../../other"
        index.write_text(json.dumps(state), "utf-8")
        with self.assertRaisesRegex(RuntimeError, "identity directory"):
            self.check()

    def test_the_private_visit_cannot_be_proved_by_ordinary_traffic(self):
        with self.assertRaisesRegex(RuntimeError, "temporary visit"):
            requests(self.data, partitioned=True)
        self.prepare_partition()
        self.log.write_text(self.log.read_text(encoding="utf-8").replace("/icons/three.png", "/different"),
                            "utf-8")
        with self.assertRaisesRegex(RuntimeError, "temporary visit"):
            requests(self.data, partitioned=True)

    def test_upgrade_writers_are_bound_to_their_registered_fixture_and_checkout(self):
        ctx = self.ctx.fixture_context
        ctx.cfg = {"app": {"mode": "native"}}
        ctx.fixtures = ["reset_db", "browser_site", "browser_pre_v2"]
        with patch.object(browser_upgrade.platform, "system", return_value="Windows"):
            with self.assertRaisesRegex(RuntimeError, "controlled site"):
                browser_upgrade.setup(ctx)
            ctx.case_id = browser_upgrade.BASELINE
            ctx.fixtures[-1] = "browser_v0613"
            with self.assertRaisesRegex(RuntimeError, "controlled site"):
                browser_upgrade.setup(ctx)
        with patch.dict("os.environ", {"TAOMNI_QA_BROWSER_PRE_V2": str(self.data),
                                       "TAOMNI_QA_BROWSER_V0613": "relative"}):
            self.assertEqual(browser_upgrade.writer_root(browser_upgrade.BASELINE), self.data)
            with self.assertRaises(RuntimeError):
                browser_upgrade.writer_root(CASE)

    def test_redirected_historical_inputs_are_rejected(self):
        alias = self.data / "alias"
        alias.hardlink_to(self.key)
        with self.assertRaisesRegex(RuntimeError, "hard link"):
            self.check()
