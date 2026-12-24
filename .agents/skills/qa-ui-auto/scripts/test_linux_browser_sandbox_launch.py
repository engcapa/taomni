import json
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
import unittest
from qa_ui_auto.linux_sandbox_readiness import PROBE, classification, matches, run
from qa_ui_auto.steps import StepError


class LinuxBrowserLaunch(unittest.TestCase):
    def test_independent_probe_is_fixed_and_parses_without_executing_gtk(self):
        compile(PROBE, "<independent offline probe>", "exec")
        self.assertIn("set_sandbox_enabled(True)", PROBE)
        self.assertNotIn("set_sandbox_enabled(False)", PROBE)
        self.assertNotIn("load_uri", PROBE)
        self.assertIn("default-src 'none'", PROBE)

    def test_only_known_host_refusal_is_a_measured_negative(self):
        result=lambda n, text, out="": subprocess.CompletedProcess([],n,out,text)
        self.assertEqual(classification(result(0,"","qa.gtk-independent:rendered\n")), "launched")
        self.assertEqual(classification(result(43,"","qa.gtk-independent:limited\n")), "reported-limited")
        for code, marker in ((0, ""), (43, ""), (0, "qa.gtk-independent:limited"),
                             (43, "qa.gtk-independent:rendered"), (62, "qa.gtk-independent:rendered")):
            with self.assertRaises(StepError):
                classification(result(code, "", marker))
        self.assertEqual(classification(result(-5,"bwrap: Permission denied\nFailed to fully launch dbus-proxy")), "sandbox-launch-refused")
        for n, message in ((61,""),(1,"ImportError"),(-11,"crash"),(1,"Permission denied")):
            with self.assertRaises(StepError): classification(result(n,message))

    def test_failed_launch_requires_matching_live_ui_and_no_recovery_option(self):
        s=dict(alive=True,title="",hint="sandboxLaunchUnverified",review=False,retry=False,external=False,startRejected=True)
        self.assertTrue(matches("sandbox-launch-refused",s))
        self.assertFalse(matches("sandbox-launch-refused",{**s,"startRejected":False}))
        self.assertFalse(matches("sandbox-launch-refused",{k:v for k,v in s.items() if k!="startRejected"}))
        self.assertFalse(matches("launched",{**s,"hint":"","title":"Page A"}))
        self.assertFalse(matches("launched",s))
        self.assertFalse(matches("reported-limited",s))
        for k in ("review","retry","external"):
            self.assertFalse(matches("sandbox-launch-refused",{**s,k:True}))
        self.assertFalse(matches("sandbox-launch-refused",{**s,"alive":False}))
        self.assertFalse(matches("sandbox-launch-refused",{**s,"hint":"someOtherError"}))

    def test_unavailable_measurement_cannot_pass_by_only_checking_a_healthy_ui(self):
        with tempfile.TemporaryDirectory() as d:
            ctx = SimpleNamespace(case_dir=Path(d), dry_run=False)
            result = subprocess.CompletedProcess([], 62, "", "must not be persisted")
            with patch("qa_ui_auto.linux_sandbox_readiness.platform.system", return_value="Linux"), \
                    patch("qa_ui_auto.linux_sandbox_readiness.subprocess.run", return_value=result) as spawn:
                with self.assertRaisesRegex(StepError, "introspection-unavailable"):
                    run(ctx, None)
            self.assertEqual(spawn.call_args.args[0][:3], ["/usr/bin/python3", "-I", "-c"])
            self.assertEqual(json.loads((Path(d) / "linux-browser-sandbox-probe.json").read_text()),
                             {"schema": "qa.independent-gtk-probe.v1",
                              "phase": "introspection-unavailable", "returned": 62})
            self.assertFalse((Path(d) / "linux-browser-sandbox-launch.json").exists())

    def test_ci_provisions_and_checks_the_versioned_qa_typelibs_on_native_execution_hosts(self):
        recipe = Path(__file__).with_name("ci_linux_setup.sh").read_text()
        run_section = recipe.split('if [[ "${QA_OPERATION:-run}" == run ]]; then', 1)[1]
        self.assertIn("gir1.2-gtk-3.0 gir1.2-webkit2-4.1 gir1.2-atspi-2.0", run_section)
        # The selected native probe, not unrelated CI jobs, verifies actual GI.
        self.assertIn("gi.require_version('WebKit2','4.1')", PROBE)
        self.assertIn("from gi.repository import Gtk, WebKit2, GLib", PROBE)

    @patch("qa_ui_auto.fixtures.browser_limited_process.platform.system", return_value="Linux")
    def test_only_a_measured_enabled_sdk_flag_is_a_limited_case_fixture_skip(self, _system):
        from qa_ui_auto.fixtures import FixtureSkip, browser_limited_process
        ctx = SimpleNamespace(cfg={"app": {"mode": "native"}})
        for code, out, expected in ((0, "enabled", FixtureSkip), (0, "unavailable", None),
                                    (0, "", RuntimeError), (1, "unavailable", RuntimeError)):
            result = subprocess.CompletedProcess([], code, out, "")
            with self.subTest(code=code, out=out), patch.object(
                    browser_limited_process.subprocess, "run", return_value=result) as spawn:
                if expected is None:
                    self.assertIsNone(browser_limited_process.setup(ctx))
                else:
                    with self.assertRaises(expected) as failure:
                        browser_limited_process.setup(ctx)
                    self.assertIs(type(failure.exception), expected)
                command = spawn.call_args.args[0]
                self.assertEqual(command[:3], ["/usr/bin/python3", "-I", "-c"])
                self.assertIn("set_sandbox_enabled(True)", command[-1])
                self.assertNotIn("set_sandbox_enabled(False)", command[-1])
