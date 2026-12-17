"""Check application ownership and dispatch without sending OS input."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.browser_probes import _native_click
from qa_ui_auto.native_extensions import _native_click_in_frame
from qa_ui_auto.steps import StepError


@patch("platform.system", return_value="Darwin")
class MacBrowserClickTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.ctx = Mock(case_dir=Path(directory.name))
        self.ctx.session.application = "/qa/taomni"
        origin = "http://127.0.0.1:4080"
        targets = {"/": {"download": {"x": 80, "y": 45}}}
        fixture = patch("qa_ui_auto.browser_probes._require_native_manifest",
                        return_value={"origin": origin, "clickTargets": targets})
        fixture.start()
        self.addCleanup(fixture.stop)
        self.state = {
            "phase": "ready", "address": origin + "/",
            "slot": {"x": 12, "y": 54, "width": 710, "height": 460},
            "viewport": {"width": 800, "height": 600},
        }
        self.args = {"native_page": "/", "native_target": "download", "settle_ms": 0}

    @patch("subprocess.run")
    def test_translates_slot_and_records_single_dispatch(self, run, _):
        self.ctx.session.execute.return_value = self.state
        run.return_value = Mock(stdout="{}", stderr="", returncode=0)
        _native_click(self.ctx, self.args)
        run.assert_called_once()
        env = run.call_args.kwargs["env"]
        self.assertEqual(env["QA_HTML_APPLICATION"], "/qa/taomni")
        self.assertEqual(float(env["QA_HTML_CLIENT_X"]), 92)
        self.assertEqual(float(env["QA_HTML_CLIENT_Y"]), 99)
        record = json.loads((self.ctx.case_dir / "browser-site-clicks.jsonl").read_text())
        self.assertTrue(record["dispatched"])

    @patch("subprocess.run")
    def test_changed_origin_aborts_before_input(self, run, _):
        self.ctx.session.execute.side_effect = [self.state, dict(self.state, address="https://other.test/")]
        with self.assertRaisesRegex(StepError, "controlled page changed"):
            _native_click(self.ctx, self.args)
        run.assert_not_called()

    @patch("subprocess.run")
    def test_opaque_frame_refuses_an_occluded_target(self, run, _):
        self.ctx.session.execute.return_value = {"hit": False, "sandbox": "allow-scripts"}
        with self.assertRaisesRegex(StepError, "occluded"):
            _native_click_in_frame(self.ctx, {
                "frame": '[data-testid="html-frame"]', "selector": "#spoof-invalid",
                "point": {"x": 382, "y": 25},
            })
        run.assert_not_called()
