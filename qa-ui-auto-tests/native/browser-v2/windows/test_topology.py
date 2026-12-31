"""Only the signed comparison host may announce a child before CEF starts."""
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import MagicMock, call, patch

if sys.platform == "win32":
    from candidate import EXE, HOST
    from engine import BOOTSTRAP, exercise, private_environment
    from topology import Topology, host_receipt


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class HostTests(unittest.TestCase):
    def setUp(self):
        self.job = MagicMock(pid=131)
        self.job.members.return_value = {131, 132}
        self.observed = [
            {"role": "browser", "pid": 132, "integrityRid": 8192},
            {"role": "renderer", "pid": 133, "restricted": True, "integrityRid": 0},
            {"role": "gpu-process", "pid": 134, "restricted": True, "integrityRid": 4096},
            {"role": "utility", "pid": 135, "service": "network.mojom.NetworkService",
             "sandbox": "network", "integrityRid": 4096, "containerSid": "isolated",
             "appContainer": True, "lpac": True},
        ]
        self.record = {"events": [], "expectedNetworkSid": "isolated", "pid": self.job.pid,
                       "jobTimeline": {"processes": [
                           {"role": "host", "pid": 131, "integrityRid": 8192}, *self.observed,
                       ]}}
        self.runtime = Path.cwd()
        self.layout = Topology(self.job, self.runtime, self.record, True)
        self.pipe = MagicMock()

    def test_pre_bootstrap_receipt_is_bound_to_a_real_job_child_and_image(self):
        import os
        host, browser = MagicMock(), MagicMock()
        host.ppid.return_value, browser.ppid.return_value = os.getpid(), self.job.pid
        host.exe.return_value = str(self.runtime / HOST)
        browser.exe.return_value = str(self.runtime / EXE)
        host.environ.return_value = {}
        host.cmdline.return_value = [host.exe.return_value]
        browser.cmdline.return_value = [browser.exe.return_value]
        processes = {131: host, 132: browser}
        with patch("topology.psutil.Process", side_effect=processes.__getitem__), \
                patch("topology.inspect_token", return_value={}):
            self.assertTrue(self.layout.event("host-child 132", "starting", set()))
            self.assertEqual(self.record["host"]["childPid"], 132)
            for pid in (131, 135):
                with self.assertRaises(ValueError):
                    host_receipt(self.job, pid, self.runtime)
            with self.assertRaises(ValueError):
                self.layout.event("host-child 132", "starting", set())
            for method, value, message in [
                (host.ppid, 1, "ancestry"), (browser.ppid, 1, "ancestry"),
                (browser.exe, "other.exe", "path"), (host.exe, "other.exe", "path"),
                (host.cmdline, ["host", "--flag"], "switches"),
                (host.environ, {"TAOMNI_CEF_QA_PIPE": "opaque"}, "private supervisor"),
                (host.memory_maps, [MagicMock(path="libcef.dll")], "load the engine"),
            ]:
                previous = method.return_value
                method.return_value = value
                with self.assertRaisesRegex(ValueError, message):
                    host_receipt(self.job, 132, self.runtime)
                method.return_value = previous

    def test_bad_or_missing_supervisor_messages_fail_closed(self):
        for line in (BOOTSTRAP, "host-child 0", "host-child 042", "host-child 4294967296",
                     "host-child 99 private", "host-exit 0", "host-error 104"):
            with self.subTest(line=line), self.assertRaises(ValueError):
                self.layout.event(line, "starting", set())
        direct = Topology(self.job, self.runtime, self.record, False)
        with self.assertRaises(ValueError):
            direct.event("host-child 132", "starting", set())

    def drive(self, mode, events, exits):
        self.job.exit_status.side_effect = exits
        self.pipe.receive.side_effect = events
        with patch("topology.host_receipt", return_value={"pid": 131}), \
                patch("engine.window_receipt") as window, \
                patch("engine.loaded_libraries"), patch("engine.observe_members", return_value=self.observed), \
                patch("engine.check_sandbox") as checked, patch("engine.frame", return_value=True):
            exercise(self.job, self.pipe, self.runtime, self.runtime, mode, self.record, time.monotonic())
        self.assertTrue(all(c.args[1] == 132 for c in window.mock_calls if c.args))
        return checked.call_count

    def test_hosted_control_drains_both_exit_receipts(self):
        calls = self.drive("host-window", [
            ["host-child 132", BOOTSTRAP, "launch gpu", "profile-ready", "window 22", "blank"],
            ["heartbeat"], ["loaded", "script-ready"], ["closed", "shutdown"], ["host-exit 0"],
        ], [None, None, None, 0])
        self.assertEqual(calls, 3)
        self.assertEqual(self.record["layout"], "small-host")
        self.assertEqual(self.record["childExitCode"], 0)
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F"), call(b"Q")])
        self.job.wait_empty.assert_called_once()
        self.job.terminate.assert_not_called()

    def test_a_successful_host_alone_cannot_substitute_for_an_engine_exit(self):
        with self.assertRaisesRegex(ValueError, "unconfirmed CEF child"):
            self.drive("host-window", [
                ["host-child 132", BOOTSTRAP, "profile-ready", "window 22", "blank"],
                ["heartbeat"], ["loaded", "script-ready"], ["closed", "shutdown"], [],
            ], [None, None, None, 0])

    def test_crash_only_terminates_the_owned_host_and_requires_nested_cleanup(self):
        with patch("engine._winapi.TerminateProcess") as end:
            self.drive("host-crash", [
                ["host-child 132", BOOTSTRAP, "profile-ready", "window 22", "blank"],
                ["heartbeat"], ["loaded", "script-ready"],
            ], [None, None, None, 94])
        end.assert_called_once_with(self.job.process, 94)
        self.job.wait_empty.assert_called_once()
        self.job.terminate.assert_not_called()
        self.assertEqual(self.record["events"][-1]["event"], "host-crashed-job-empty")
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F")])

    def test_environment_uses_a_run_identifier_and_no_external_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            with self.assertRaises(ValueError):
                private_environment(root, "test")
            run = root / ("run-" + "e" * 16)
            run.mkdir()
            env = private_environment(run, "opaque")
            self.assertEqual(env["TAOMNI_CEF_QA_RUN_ID"], "e" * 16)
            self.assertEqual(env["TAOMNI_CEF_QA_PIPE"], "opaque")
            for key in ("LOCALAPPDATA", "APPDATA", "USERPROFILE", "SystemDrive", "ProgramData",
                        "ALLUSERSPROFILE", "TEMP", "TMP"):
                path = Path(env[key])
                self.assertTrue(path.is_relative_to(run) and path.is_dir())
            self.assertEqual(Path(env["SystemDrive"]) / "ProgramData", Path(env["ProgramData"]))
            self.assertEqual(env["ALLUSERSPROFILE"], env["ProgramData"])
            self.assertNotIn("PYTHONPATH", env)
            self.assertNotIn("HTTP_PROXY", env)


if __name__ == "__main__":
    unittest.main()
