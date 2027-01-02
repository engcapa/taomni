"""Focus on the owned QA window before starting native recovery."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.native_steps import _press
from qa_ui_auto.steps import StepError


class RecoveryFocus(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.ctx = Mock(case_dir=Path(directory.name))
        self.ctx.session.application = "app.exe"
        self.ctx.session.request.return_value = {"title": "QA", "width": 800, "height": 600}
        self.args = dict(selector="#open", key="Enter", activate_windows=True)

    @patch("platform.system", return_value="Windows")
    @patch("subprocess.run")
    def test_activation_precedes_scoped_press(self, run, _):
        run.return_value = Mock(returncode=0, stdout="focused\n")
        _press(self.ctx, self.args)
        self.assertIn("[QaPaste]::FocusOnly", run.call_args.args[0][-1])
        self.assertNotIn("[QaPaste]::Run", run.call_args.args[0][-1])
        self.ctx.session.focus.assert_called_once_with("#open")
        self.ctx.session.press_combo.assert_called_once_with("Enter")

    @patch("platform.system", return_value="Windows")
    @patch("subprocess.run")
    def test_never_dispatch_or_report_untrusted_output(self, run, _):
        for rc, output in [(0, "inactive-child"), (0, "background"), (1, "focused"), (0, "private")]:
            run.return_value = Mock(returncode=rc, stdout=output)
            with self.assertRaises(StepError):
                _press(self.ctx, self.args)
        self.ctx.session.focus.assert_not_called()
        self.ctx.session.press_combo.assert_not_called()
        self.assertEqual((self.ctx.case_dir / "windows-focus.log").read_text().splitlines(),
                         ["inactive-child", "background", "unverified", "unverified"])

    @patch("subprocess.run")
    def test_opt_in_only(self, run):
        for system in ("Linux", "Darwin", "Windows"):
            with patch("platform.system", return_value=system):
                _press(self.ctx, dict(self.args, activate_windows=system != "Windows"))
        run.assert_not_called()
