"""Synthetic row and path checks. No runner receipt is issued."""
from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

from check_linux_legacy_runs import attempt, checked_file, execution_contract, record, verify_run


KEY = "TC-BROWSER-001"
CASE = {
    "id": KEY, "modes": ["browser", "native"], "steps": [{"open": "local"}, {"assert_visible": "owner"}],
    "verification": {"review": "reviewed", "requirements": [
        {"id": "R1", "requirement": "Owner", "actions": [1], "checkpoints": [{"step": 2}], "results": [2]},
    ]},
}
SHA = "a" * 64


def result(status="passed"):
    row = dict(id=KEY, case_sha256=SHA, status=status, failure=None, fixtures_skipped=None,
               duration_sec=0.5, step_count=2, step_timings=[
                   dict(index=1, verb="open", status="passed", duration_sec=0.1),
                   dict(index=2, verb="assert_visible", status=status, duration_sec=0.4),
               ])
    if status == "failed":
        row.update(failure=dict(step_index=2, verb="assert_visible", message="private"))
    elif status == "skipped":
        row.pop("step_timings")
        row.update(fixtures_skipped="private")
    row["verification"] = execution_contract(CASE["verification"], row, dry_run=False)
    return row


class Evidence(unittest.TestCase):
    def test_reconcile_each_status_without_exporting_payloads(self):
        for status in ("passed", "failed", "skipped"):
            entry = attempt(result(status), CASE, SHA, "native")
            self.assertEqual(entry["status"], status)
            self.assertNotIn("private", str(entry))
            if status == "failed":
                self.assertEqual((entry["failedStep"], entry["failedAction"]), (2, "assert_visible"))

    def test_reject_partial_or_changed_success(self):
        for field, value in [("case_sha256", "b" * 64), ("step_count", 1), ("step_timings", []),
                             ("fixtures_skipped", "skip"), ("verification", {}),
                             ("failure", {"step_index": 1}), ("duration_sec", float("nan"))]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                attempt({**result(), field: value}, CASE, SHA, "native")
        for field, value in [("index", 1), ("verb", "open"), ("status", "failed")]:
            changed = result()
            changed["step_timings"][-1][field] = value
            with self.assertRaises(ValueError):
                attempt(changed, CASE, SHA, "browser")

    def test_reject_hidden_failure_unexplained_skip_and_wrong_platform(self):
        failed = result("failed")
        failed["failure"]["step_index"] = 1
        for row in (failed, {**result("skipped"), "fixtures_skipped": None}, {**result(), "status": "skipped"}):
            with self.assertRaises(ValueError):
                attempt(row, CASE, SHA, "browser")
        with self.assertRaises(ValueError):
            attempt(result(), {**CASE, "native_platforms": ["Windows"]}, SHA, "native")

    def test_require_the_same_build_runner_selection_and_summary(self):
        identity = {"source_sha256": SHA, "runner_sha256": "b" * 64}
        binary = "c" * 64
        start, end = "2026-01-01T00:00:00+00:00", "2026-01-01T00:00:01+00:00"
        summary = dict(schema="qa-ui-auto.summary.v1", platform="Linux", mode="native", dry_run=False,
                       identity=identity, identity_stable=True, conditions_sha256=SHA, exit_code=0,
                       started_at=start, finished_at=end, cases=[result()],
                       totals=dict(total=1, passed=1, failed=0, skipped=0),
                       selection=dict(requested=[KEY], selected=[KEY], not_selected=[]),
                       native_identity=dict(identifier="com.taomni.app.qa", profile="release",
                                            binary_sha256=binary, source_sha256=SHA))
        metadata = dict(purpose="native-runner", exitCode=0, startedAt=start, finishedAt=end)

        def check(row, compiled=binary):
            return verify_run(Path("example"), row, metadata, identity, {KEY: (CASE, SHA)}, compiled)

        self.assertEqual(check(summary)["counts"]["passed"], 1)
        self.assertEqual(check({**summary, "finished_at": start})["reportDelaySec"], 1.0)
        with self.assertRaisesRegex(ValueError, "timeline"):
            check({**summary, "finished_at": "2026-01-01T00:00:02+00:00"})
        with self.assertRaises(ValueError):
            check(summary, SHA)
        for field, value in [("identity_stable", False), ("identity", {}), ("finished_at", "changed"),
                             ("cases", [result(), result()]), ("dry_run", True), ("totals", {}),
                             ("platform", "Windows")]:
            with self.assertRaises(ValueError):
                check({**summary, field: value})
        for field in ("requested", "selected", "not_selected"):
            changed = deepcopy(summary)
            changed["selection"][field].append("extra")
            with self.assertRaises(ValueError):
                check(changed)

    def test_artifacts_are_unique_and_canonical(self):
        with self.assertRaises(ValueError):
            record(b'{"cases":[], "cases":[]}')
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            report = root / "summary.json"
            report.write_bytes(b"{}")
            self.assertEqual(checked_file(root, report.name), report)
            (root / "alias").symlink_to(report)
            for name in ("alias", "./summary.json", "../summary.json", str(report), "folder\\summary.json"):
                with self.assertRaises(ValueError):
                    checked_file(root, name)
            (root / "extra").hardlink_to(report)
            with self.assertRaises(ValueError):
                checked_file(root, report.name)
