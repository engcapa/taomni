import json
from pathlib import Path
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

from qa_ui_auto import browser_tracing, runner, storage_checks, storage_evidence
from qa_ui_auto.steps import StepError


class StorageEvidence(unittest.TestCase):
    def test_verification_alert_only_reports_a_fixed_category_for_exact_public_text(self):
        selector = '[data-testid="storage-security-dialog"] [role="alert"]'
        expected = "Incorrect master password"
        public = "Local verification expired. Return to this window and verify your master password again."
        root = Path("reports")
        for name, text, known in (
            ("TC-STORAGE-010", public, True),
            ("TC-STORAGE-010", public + " sensitive", False),
            ("TC-STORAGE-010", "sensitive", False),
            ("TC-STORAGE-011", public, False),
        ):
            with self.subTest(case=name, recognized=known):
                result = {"failure": {
                    "verb": "assert_text", "step_index": 46,
                    "args": {"selector": selector, "contains": expected},
                    "message": f"assert_text failed: {selector!r} did not contain {expected!r}; last text={text!r}",
                    "artifacts": {"dom": "sensitive"},
                }}
                storage_evidence.native_diagnostics(root / name, root, result)
                self.assertEqual("AUTH_EXPIRED" in result["failure"]["message"], known)
                self.assertNotIn(text, json.dumps(result))
                self.assertNotIn("sensitive", json.dumps(result))
                self.assertIsNone(result["failure"]["args"])

    def test_private_cases_do_not_record_dom_credentials_or_qr_images(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for name in storage_evidence.PRIVATE_CASES:
                with self.subTest(case=name):
                    folder = root / name
                    context, page, session = Mock(), Mock(), Mock()
                    context.pages = []
                    trace = browser_tracing.start(context, {"id": name})
                    problem = runner._capture_failure(page, folder, 12, "fill",
                        {"value": "sensitive"}, "sensitive", [{"message": "sensitive"}])
                    browser_tracing.finish(context, Mock(), folder, root, problem, trace)
                    self.assertFalse(trace["started"])
                    self.assertFalse(context.tracing.mock_calls)
                    self.assertFalse(page.mock_calls)
                    self.assertEqual(problem["step_index"], 12)
                    self.assertNotIn("sensitive", json.dumps(problem))
                    self.assertEqual({}, runner._capture_native_failure(session, folder))
                    storage_evidence.native_console(session, folder)
                    result = {"status": "failed", "failure": {"verb": "fill",
                        "args": "sensitive", "message": "sensitive", "step_index": 12}}
                    storage_evidence.native_diagnostics(folder, root, result)
                    self.assertEqual(problem, result["failure"])
                    self.assertFalse(session.mock_calls)
                    self.assertFalse(list(folder.iterdir()))

    def test_unrelated_cases_keep_diagnostics(self):
        with tempfile.TemporaryDirectory() as temp:
            session = Mock()
            session.console_entries.return_value = [{"message": "example"}]
            folder = Path(temp) / "TC-SYNC-008"
            folder.mkdir()
            storage_evidence.native_console(session, folder)
            self.assertEqual(json.loads((folder / "console.json").read_text()), [{"message": "example"}])
            self.assertTrue(browser_tracing.start(Mock(), {"id": folder.name})["started"])


class StorageChecks(unittest.TestCase):
    def test_restarts_and_incremental_managed_spaces_preserve_original_bindings(self):
        with tempfile.TemporaryDirectory() as temp:
            ctx = SimpleNamespace(case_dir=Path(temp) / "TC-STORAGE-016")
            ctx.case_dir.mkdir()
            datasets = [[kind + "-private-id", "private-connection", "", None, False, kind, True]
                        for kind in ("notes", "totp")]
            spaces = [["private-" + str(i), "private-connection", "", "private-store", False,
                       "encrypted", None] for i in range(2)]
            for phase, count in (("baseline", 0), ("restarted", 0), ("first-space", 1),
                                 ("second-space", 2), ("reopened", 2)):
                status = {"datasets": datasets, "spaces": spaces[:count],
                          "stores": [["private-store", 1, True]] if count else []}
                with patch.object(storage_checks, "read_status", return_value=status):
                    storage_checks.native_scopes(ctx, phase)
            report = (ctx.case_dir / "storage-scopes.jsonl").read_text()
            self.assertEqual(len(report.splitlines()), 5)
            self.assertNotIn("private", report)
            for key, field, new in (("datasets", 0, "changed-id"), ("datasets", 3, "private-store"),
                                    ("spaces", 5, "original"), ("stores", 1, 2)):
                with self.subTest(field=key), self.assertRaises(StepError):
                    current = json.loads(json.dumps(status))
                    current[key][0][field] = new
                    with patch.object(storage_checks, "read_status", return_value=current):
                        storage_checks.native_scopes(ctx, "reopened")

    @patch.object(storage_checks.time, "sleep")
    def test_wkwebview_settles_only_the_initial_focus_before_sampling(self, _):
        with tempfile.TemporaryDirectory() as temp:
            ctx = SimpleNamespace(case_dir=Path(temp), session=Mock())
            path = ctx.case_dir / "storage-focus-settle.json"
            for bad in (False, ["private", 1, 2, 3]):
                ctx.session.execute.side_effect = [True, bad]
                with self.assertRaises(StepError):
                    storage_checks.settle_wkwebview_focus(ctx)
                self.assertFalse(path.exists())
            ctx.session.execute.side_effect = [True, None, [18, 310, 0, 95]]
            storage_checks.settle_wkwebview_focus(ctx)
            self.assertEqual(json.loads(path.read_text()), dict(frames=18, elapsedMs=310, dx=0, dy=95))

    def test_frame_evidence_fails_on_any_shift_or_incomplete_sampling(self):
        with tempfile.TemporaryDirectory() as temp:
            ctx = SimpleNamespace(case_dir=Path(temp))
            keys = ("neighbor", "actions", "label", "panelText", "live", "focus", "missing", "hidden")
            sample = dict.fromkeys(keys, 0)
            sample.update(frames=36000, elapsedMs=600001, longestGap=40)
            storage_checks.verify_frames(ctx, sample, 600)
            for field in (*keys, "frames", "elapsedMs"):
                with self.subTest(field=field), self.assertRaises(StepError):
                    storage_checks.verify_frames(ctx, {**sample, field: 1}, 600)
            for invalid in ({"private": 1}, {"requests": ["private"]}, {"frames": "private"}):
                with self.assertRaises(StepError):
                    storage_checks.verify_frames(ctx, {**sample, **invalid}, 600)
            self.assertNotIn("private", (ctx.case_dir / "storage-quiet.json").read_text())
