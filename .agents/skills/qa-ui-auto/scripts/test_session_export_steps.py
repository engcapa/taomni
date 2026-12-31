"""Round-trip the exact download from this case through a browser file chooser."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock

from qa_ui_auto.steps import StepContext, StepError
from qa_ui_auto.steps.file_open import assert_download, choose_session_export


class SessionExportTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.page = MagicMock()
        self.ctx = StepContext(self.page, "case", Path(tmp.name), {}, {}, step_index=3)
        self.args = {"step": 3, "trigger": "#import"}

    def export(self, name="test.csv"):
        download = self.page.expect_download.return_value.__enter__.return_value.value
        download.suggested_filename = name
        download.failure.return_value = None
        download.save_as.side_effect = lambda p: p.write_bytes(b"bookmark")
        assert_download(self.ctx, {"trigger": "#save", "filename": name, "contains": ["bookmark"]})
        self.ctx.step_index = 4

    def test_chooser_receives_verified_bytes(self):
        self.export("sample.taomni-sessions.json")
        choose_session_export(self.ctx, self.args)
        picker = self.page.expect_file_chooser.return_value.__enter__.return_value.value
        picker.set_files.assert_called_once_with({
            "name": "sample.taomni-sessions.json", "mimeType": "application/json", "buffer": b"bookmark",
        })
        self.page.locator.assert_called_with("#import")

    def test_changed_bytes_never_reach_chooser(self):
        self.export()
        (self.ctx.case_dir / "download-3-test.csv").write_bytes(b"edited")
        with self.assertRaisesRegex(StepError, "changed"):
            choose_session_export(self.ctx, self.args)
        self.page.expect_file_chooser.assert_not_called()

    def test_requires_this_cases_prior_session_download(self):
        self.export("other.pdf")
        with self.assertRaisesRegex(StepError, "earlier"):
            choose_session_export(self.ctx, self.args)
        self.page.expect_file_chooser.assert_not_called()

    def test_no_file_paths_or_future_steps(self):
        self.export()
        for args in [dict(self.args, path="other.csv"), dict(self.args, step=True), dict(self.args, step=4)]:
            with self.assertRaises(StepError):
                choose_session_export(self.ctx, args)
        self.page.expect_file_chooser.assert_not_called()
