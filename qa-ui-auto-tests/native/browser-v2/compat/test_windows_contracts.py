"""Offline checks for the standalone Windows diagnostics job."""
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import windows_contracts as checks


class WindowsContractTests(unittest.TestCase):
    def test_authorization_is_bound_to_clean_hosted_windows_and_checkout(self):
        head = "a" * 40
        env = dict(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted",
                   GITHUB_EVENT_NAME="workflow_dispatch", QA_GROUP="windows-contracts",
                   RUNNER_OS="Windows", RUNNER_ARCH="X64", GITHUB_SHA=head, GITHUB_RUN_ID="41", GITHUB_RUN_ATTEMPT="1")
        self.assertTrue(checks.authorized(env, head))
        self.assertFalse(checks.authorized(env, "b" * 40))
        for key in (*env, "TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_PUBLIC",
                    "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_CEF_COMPAT_PIN", "QA_NATIVE_ARTIFACT"):
            with self.subTest(key=key):
                self.assertFalse(checks.authorized({**env, key: "unexpected"}, head))

    def test_broker_unit_requires_assertions_and_propagates_failed_binary(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(checks.subprocess, "run") as run:
            run.side_effect = [None, RuntimeError("rejected")]
            with self.assertRaisesRegex(RuntimeError, "rejected"):
                checks.broker_tests(Path(folder))
            self.assertIn("/UNDEBUG", run.call_args_list[0].args[0])
            self.assertTrue(run.call_args_list[1].kwargs["check"])

    def test_require_real_duplex_test_name_and_no_skips(self):
        success = ("test_duplex_reads_progress_during_a_blocked_frame "
                   "(__main__.TransportTest.test_duplex_reads_progress_during_a_blocked_frame) ... ok\n"
                   "Ran 4 tests in 11.1s\n\nOK\n")
        with tempfile.TemporaryDirectory() as folder, patch.object(checks.subprocess, "run") as run:
            run.return_value = SimpleNamespace(returncode=0, stdout="", stderr=success)
            checks.transport(Path(folder))
            self.assertIn("cl.exe", run.call_args_list[0].args[0])
            for rc, text in ((1, success), (0, success.replace(" ... ok", " ... skipped")),
                             (0, success.replace("duplex", "other")), (0, success.rstrip() + " (skipped=1)")):
                run.return_value = SimpleNamespace(returncode=rc, stdout="", stderr=text)
                with self.assertRaises(ValueError):
                    checks.transport(Path(folder))


@unittest.skipUnless(os.name == "nt" and not os.environ.get("GITHUB_ACTIONS"),
                     "Local Windows pipe checks run separately on the hosted contract runner")
class LocalPipeTests(unittest.TestCase):
    def test_session_transport(self):
        with tempfile.TemporaryDirectory() as folder:
            checks.transport(Path(folder))
