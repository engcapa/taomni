import json
import tempfile
from pathlib import Path
from unittest import TestCase
from unittest.mock import Mock, patch

from qa_ui_auto.screenshot_scenarios import SCENARIOS, run_scenario
from qa_ui_auto.steps import StepError


class ScreenshotScenariosTest(TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.ctx = Mock()
        self.ctx.case_dir = Path(self.tmp.name)

    def test_schema_and_runner_accept_the_same_native_scenarios(self):
        schema_path = Path(__file__).resolve().parent.parent / "schema" / "testcase.schema.json"
        schema = json.loads(schema_path.read_text(encoding="utf-8"))
        scenarios = schema["$defs"]["step"]["properties"]["native_screenshot_scenario"]["properties"]["scenario"]["enum"]
        self.assertEqual(len(scenarios), len(set(scenarios)))
        self.assertEqual(set(scenarios), set(SCENARIOS))

    def test_private_ocr_requires_only_the_fixed_fixture_and_a_bound_one_use_result(self):
        region = dict(recognized=True, bound=True, oneRelease=True, private=True, separate=True, revoked=True)
        details = dict(recognized=True, version="0.1.6", bound=True, oneRelease=True, private=True, region=region)
        good = {"scenario": "ocr-private-module"}
        for key in details:
            with self.subTest(key=key):
                payload = json.dumps({**details, key: 1})
                self.ctx.session.execute.side_effect = [True, {"done": True, "value": "OK " + payload}, True]
                with self.assertRaises(StepError):
                    run_scenario(self.ctx, good)
        self.ctx.session.execute.side_effect = [True, {"done": True, "value": "OK " + json.dumps(details)}, True]
        self.assertIn("verified", run_scenario(self.ctx, good))
        body = self.ctx.session.execute.call_args_list[-3].args[0]
        self.assertIn('"screenshot_qa_ocr_redact", {"expectPrivate": true}', body)
        for field in ["path", "command", "image", "format", "signed_renderer"]:
            with self.assertRaises(StepError):
                run_scenario(self.ctx, {**good, field: "untrusted"})

    def test_private_region_rejects_each_missing_or_wrong_check_without_retaining_untrusted_values(self):
        checks = dict(recognized=True, bound=True, oneRelease=True, private=True, separate=True, revoked=True)
        other = dict(recognized=True, version="0.1.6", bound=True, oneRelease=True, private=True)
        scenario = {"scenario": "ocr-private-module"}
        for name in checks:
            for invalid in [{**checks, name: 1}, {k: v for k, v in checks.items() if k != name}]:
                payload = json.dumps({**other, "region": invalid})
                self.ctx.session.execute.side_effect = [True, {"done": True, "value": "OK " + payload}, True]
                with self.assertRaises(StepError):
                    run_scenario(self.ctx, scenario)
        leaked = "private-fixture-value"
        valid = json.dumps({**other, "region": checks})
        for result in [{"value": "OK " + valid.replace('"region":', '"region":1,"region":')},
                       {"value": "OK " + json.dumps(other)},
                       {"error": leaked}, {"value": "FAIL " + leaked},
                       {"value": "OK " + json.dumps({**other, "region": {**checks, "png": leaked}})},
                       {"value": "OK " + valid, "text": leaked}]:
            self.ctx.session.execute.side_effect = [True, {"done": True, **result}, True]
            with self.assertRaises(StepError) as exc:
                run_scenario(self.ctx, scenario)
            self.assertNotIn(leaked, str(exc.exception))
        files = list(self.ctx.case_dir.glob("screenshot-ocr-private-module-*.json"))
        self.assertTrue(files)
        self.assertFalse(any(leaked in p.read_text() for p in files))

    def test_settles_promises_instead_of_serializing_pending_promise(self):
        self.ctx.session.execute.side_effect = [True, {"done": False},
            {"done": True, "value": 'OK {"frames":30}'}, True]
        with patch("qa_ui_auto.screenshot_scenarios.time.sleep"):
            result = run_scenario(self.ctx, {"scenario": "record", "format": "mp4", "secs": 3})
        self.assertIn("verified", result)
        script = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertIn('"screenshot_qa_record"', script)
        self.assertIn(".then(", script)
        self.assertTrue(script.endswith("return true;"))
        evidence = json.loads(next(self.ctx.case_dir.glob("screenshot-record-mp4-*.json")).read_text())
        self.assertEqual(evidence["result"]["value"], 'OK {"frames":30}')

    def test_failure_and_rejection_are_not_passes_and_keep_evidence(self):
        for state in ({"done": True, "value": 'FAIL {"frames":2}'},
                      {"done": True, "error": "permission denied"},
                      {"done": True, "value": "OK {}"}):
            with self.subTest(state=state):
                self.ctx.session.execute.side_effect = [True, state, True]
                with self.assertRaises(StepError), patch("qa_ui_auto.screenshot_scenarios.time.sleep"):
                    run_scenario(self.ctx, {"scenario": "capture"})
                self.assertTrue(list(self.ctx.case_dir.glob("screenshot-capture-png-*.json")))

    def test_transport_failures_and_budget_timeouts_keep_evidence(self):
        from qa_ui_auto.deadline import CaseTimeout
        for error in (RuntimeError("bridge disconnected"), CaseTimeout("case expired")):
            with self.subTest(error=error):
                self.ctx.session.execute.side_effect = [True, error, True]
                with self.assertRaises((StepError, CaseTimeout)):
                    run_scenario(self.ctx, {"scenario": "capture"})
                files = list(self.ctx.case_dir.glob("screenshot-capture-png-*.json"))
                self.assertTrue(any(json.loads(path.read_text())["transportError"] == str(error) for path in files))

    def test_marker_raii_cleanup_is_a_script_not_an_async_function_body(self):
        import subprocess
        import re
        root = Path(__file__).resolve().parents[4]
        source = (root / "src-tauri/src/screenshot/qa/startup_isolation.rs").read_text(encoding="utf-8")
        script = re.search(r'self\s*\.\s*0\s*\.\s*eval\(\s*"([^"\n]+)"\s*\)', source)
        if script is None:
            self.fail("native marker cleanup eval script not found")
        expression = script.group(1)
        subprocess.run(["node", "-e", "const vm=require('node:vm');new vm.Script(process.argv[1]);", expression],
                       check=True, capture_output=True, text=True, timeout=10)

    def test_new_scenarios_only_invoke_their_fixed_commands(self):
        for scenario, command in (("current-window", "screenshot_qa_current_window"), ("pin-tools", "screenshot_qa_pin_tools"), ("pin-arrangement", "screenshot_qa_pin_arrangement"), ("scroll-manual", "screenshot_qa_scroll_manual"), ("colors", "screenshot_qa_colors"), ("capture-fidelity", "screenshot_qa_capture_fidelity"), ("ocr-redact", "screenshot_qa_ocr_redact"), ("freehand", "screenshot_qa_freehand"), ("controls", "screenshot_qa_controls"), ("full-recorder", "screenshot_qa_full_recorder"), ("scroll-permission-error", "screenshot_qa_scroll_permission_error"), ("capture-permission-error", "screenshot_qa_capture_permission_error"), ("escape-entry", "screenshot_qa_escape_entry"), ("startup-timing", "screenshot_qa_startup_timing"), ("startup-isolation", "screenshot_qa_startup_isolation"), ("startup-flash", "screenshot_qa_startup_flash"), ("clipboard-retry", "screenshot_qa_clipboard_retry"), ("resident-overlay", "screenshot_qa_resident_overlay"), ("x11-compositor-bypass", "screenshot_qa_x11_compositor_bypass")):
            self.ctx.session.execute.side_effect = [True, {"done": True, "value": 'OK {"pixels":100}'}, True]
            run_scenario(self.ctx, {"scenario": scenario})
            self.assertIn(command, self.ctx.session.execute.call_args_list[-3].args[0])

    def test_startup_measurement_waits_longer_than_the_default_scenario(self):
        from qa_ui_auto import screenshot_scenarios
        self.assertGreater(screenshot_scenarios.DEADLINES["startup-timing"], screenshot_scenarios.DEFAULT_DEADLINE)
        self.assertTrue(set(screenshot_scenarios.DEADLINES) <= set(SCENARIOS))

    def test_macos_source_passes_only_the_format_to_fixed_command(self):
        self.ctx.session.execute.side_effect = [True, {"done": True, "value": 'OK {"streamOpens":0,"snapshotReads":20}'}, True]
        run_scenario(self.ctx, {"scenario": "macos-capture-source", "format": "gif"})
        script = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertIn('"screenshot_qa_macos_capture_source"', script)
        self.assertIn('{"format": "gif"}', script)

    def test_signed_recorder_assertion_is_passed_to_the_native_recorder(self):
        self.ctx.session.execute.side_effect = [True, {"done": True, "value": 'OK {"frames":30}'}, True]
        run_scenario(self.ctx, {"scenario": "recorder", "format": "mp4", "signed_renderer": True})
        script = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertIn('"screenshot_qa_recorder"', script)
        self.assertIn('"expectSignedRenderer": true', script)

    def test_recorder_cancel_uses_the_running_recorder_command(self):
        self.ctx.session.execute.side_effect = [
            True, {"done": True, "value": 'OK {"tempRemoved":true}'}, True]
        run_scenario(self.ctx, {
            "scenario": "recorder-cancel", "format": "gif", "signed_renderer": True})
        script = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertIn('"screenshot_qa_recorder"', script)
        self.assertIn('"expectCancel": true', script)
        self.assertIn('"expectSignedRenderer": true', script)

    def test_rejects_arbitrary_commands_and_invalid_arguments(self):
        for args in ({"scenario": "macos-capture-source"}, {"scenario": "macos-capture-source", "format": "gif", "secs": 2}, {"scenario": "shell_exec"}, {"scenario": "record"},
                     {"scenario": "pin", "format": "gif"},
                     {"scenario": "capture", "secs": 3},
                     {"scenario": "record", "format": "gif", "secs": True},
                     {"scenario": "record", "format": "gif", "secs": 9},
                     {"scenario": "pin", "script": "anything"}):
            with self.subTest(args=args), self.assertRaises(StepError):
                run_scenario(self.ctx, args)
        self.ctx.session.execute.assert_not_called()
