import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

from qa_ui_auto import browser_tracing, runner, storage_evidence


class StorageEvidence(unittest.TestCase):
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
