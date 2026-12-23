import subprocess
import unittest
from qa_ui_auto.linux_sandbox_readiness import PROBE, classification, matches
from qa_ui_auto.steps import StepError


class LinuxBrowserLaunch(unittest.TestCase):
    def test_independent_probe_is_fixed_and_parses_without_executing_gtk(self):
        compile(PROBE, "<independent offline probe>", "exec")
        self.assertIn("set_sandbox_enabled(True)", PROBE)
        self.assertNotIn("set_sandbox_enabled(False)", PROBE)
        self.assertNotIn("load_uri", PROBE)
        self.assertIn("default-src 'none'", PROBE)

    def test_only_known_host_refusal_is_a_measured_negative(self):
        result=lambda n, text: subprocess.CompletedProcess([],n,"",text)
        self.assertEqual(classification(result(0,"")), "launched")
        self.assertEqual(classification(result(43,"")), "reported-limited")
        self.assertEqual(classification(result(-5,"bwrap: Permission denied\nFailed to fully launch dbus-proxy")), "sandbox-launch-refused")
        for n, message in ((61,""),(1,"ImportError"),(-11,"crash"),(1,"Permission denied")):
            with self.assertRaises(StepError): classification(result(n,message))

    def test_failed_launch_requires_matching_live_ui_and_no_recovery_option(self):
        s=dict(alive=True,title="",hint="sandboxLaunchUnverified",review=False,retry=False,external=False)
        self.assertTrue(matches("sandbox-launch-refused",s))
        self.assertFalse(matches("launched",s))
        self.assertFalse(matches("reported-limited",s))
        for k in ("review","retry","external"):
            self.assertFalse(matches("sandbox-launch-refused",{**s,k:True}))
        self.assertFalse(matches("sandbox-launch-refused",{**s,"alive":False}))
        self.assertFalse(matches("sandbox-launch-refused",{**s,"hint":"someOtherError"}))
