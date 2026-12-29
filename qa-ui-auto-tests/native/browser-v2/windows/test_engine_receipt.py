"""Drive failure paths only with mocked Jobs, platform APIs and a temporary output."""
from __future__ import annotations

from contextlib import nullcontext
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import DEFAULT, MagicMock, call, patch

if sys.platform == "win32":
    import engine


@unittest.skipUnless(sys.platform == "win32", "Windows supervisor only")
class FailureReceiptTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.package = SimpleNamespace(directory=self.root / "plugins/qa/versions/current",
                                       root=self.root, digest="a" * 64)
        self.output = self.root / "observation"
        self.runtime = self.root / "runtime"
        self.runtime.mkdir()
        self.pins = {"buildReceiptSha256": "b" * 64, "controllerSha256": "c" * 64}
        self.sources = MagicMock()
        self.sources.pins.return_value = self.pins
        self.mocks = self.enterContext(patch.multiple(engine, **{
            name: DEFAULT for name in (
                "authorize_installation_copy", "authorize_runtime", "network_sid", "verify_for_launch",
                "seed_profile", "observed_access", "LocalPipe", "Job", "network_profile",
                "private_environment", "JobTimeline", "capture_failure", "profile_observation",
                "window_receipt", "loaded_libraries", "observe_members", "frame", "check_tree",
                "check_permissions", "inventory", "public_files",
            )
        }))
        self.mocks["authorize_installation_copy"].return_value = {"copied": True}
        self.mocks["network_sid"].return_value = "container"
        self.mocks["authorize_runtime"].return_value = "container"
        self.mocks["observed_access"].return_value = {"client": {"read": True}}
        self.mocks["profile_observation"].return_value = {"observed": True}
        self.job = self.mocks["Job"].return_value.__enter__.return_value
        self.job.members.return_value = set()
        self.job.pid = 17
        self.job.exit_status.return_value = None
        self.pipe = self.mocks["LocalPipe"].return_value.__enter__.return_value

    def run_control(self, mode="window"):
        engine.run_engine(self.package, self.runtime, self.output, mode, sources=self.sources)

    def failure(self, phase):
        receipt = self.output / "engine.json"
        self.assertTrue(receipt.is_file(), "failed engine observation was discarded")
        record = json.loads(receipt.read_bytes())
        self.assertFalse(record["passed"])
        self.assertEqual(record["phase"], phase)
        self.assertEqual(record["archiveSha256"], self.package.digest)
        for key, pin in self.pins.items():
            self.assertEqual(record[key], pin)
        self.assertNotIn("private-path", receipt.read_text("utf-8"))
        self.assertFalse((self.output / "engine.partial").exists())
        return record

    def test_installation_access_failure_is_recorded_without_creating_a_profile(self):
        self.mocks["authorize_installation_copy"].side_effect = PermissionError("private-path")
        with self.assertRaises(PermissionError):
            self.run_control("install-window")
        report = self.failure("runtime-access")
        self.assertEqual(report["error"], "PermissionError")
        self.assertNotIn("pid", report)
        self.mocks["profile_observation"].assert_not_called()
        self.mocks["verify_for_launch"].assert_not_called()
        self.mocks["Job"].assert_not_called()

    def test_runtime_verification_rejection_survives_before_profile_and_job_setup(self):
        self.mocks["verify_for_launch"].side_effect = ValueError("image identity mismatch")
        with self.assertRaisesRegex(ValueError, "image identity"):
            self.run_control()
        report = self.failure("verify-runtime")
        self.assertEqual(report["error"], "image identity mismatch")
        self.assertEqual(report["events"], [])
        self.mocks["seed_profile"].assert_not_called()
        self.mocks["Job"].assert_not_called()

    def test_seed_failure_and_independent_profile_read_failure_are_both_retained(self):
        self.mocks["seed_profile"].side_effect = ValueError("profile seed rejected")
        self.mocks["profile_observation"].side_effect = PermissionError("private-path")
        with self.assertRaises(ExceptionGroup) as caught:
            self.run_control()
        self.assertIsInstance(caught.exception.exceptions[0], ValueError)
        self.assertIsInstance(caught.exception.exceptions[1], PermissionError)
        report = self.failure("seed-profile")
        self.assertEqual(report["failures"], ["profile seed rejected", "PermissionError"])
        self.mocks["Job"].assert_not_called()

    def test_final_controller_check_rejects_without_opening_a_timeline_or_process(self):
        self.sources.recheck.side_effect = ValueError("controller changed")
        with self.assertRaisesRegex(ValueError, "controller"):
            self.run_control()
        report = self.failure("verify-controller")
        self.assertEqual(report["remainingAfterCleanup"], [])
        self.mocks["JobTimeline"].assert_not_called()
        self.job.launch.assert_not_called()

    def test_launch_rejection_differs_from_child_startup(self):
        self.job.launch.side_effect = OSError("private-path")
        with self.assertRaises(OSError):
            self.run_control("host-window")
        report = self.failure("launch")
        self.assertNotIn("pid", report)
        self.assertEqual(report["remainingAfterCleanup"], [])
        self.pipe.receive.assert_not_called()

    def test_denied_launch_preserves_startup_phase_if_the_snapshot_also_fails(self):
        self.pipe.receive.return_value = [engine.BOOTSTRAP, "launch other-utility"]
        self.mocks["capture_failure"].side_effect = OSError("private-path")
        with self.assertRaises(ExceptionGroup):
            self.run_control("install-window")
        report = self.failure("starting")
        self.assertEqual(report["failures"], ["unreviewed child process", "OSError"])
        self.assertEqual(report["events"][-1]["event"], "launch other-utility")
        self.assertEqual(report["pid"], 17)
        self.assertEqual(report["remainingBeforeCleanup"], [])
        self.assertEqual(report["remainingAfterCleanup"], [])
        self.pipe.command.assert_not_called()

    def test_log_collection_failure_keeps_rejection_and_does_not_write_a_positive_receipt(self):
        self.pipe.receive.return_value = [engine.BOOTSTRAP, "launch other-decoder"]
        (self.runtime / "debug.log").write_text("local fixture")
        with patch.object(Path, "read_text", side_effect=PermissionError("private-path")):
            with self.assertRaises(ExceptionGroup):
                self.run_control()
        report = self.failure("starting")
        self.assertEqual(report["failures"], ["unreviewed child process", "PermissionError"])
        self.pipe.command.assert_not_called()

    def test_job_stop_error_does_not_erase_the_original_rejection_or_prevent_a_recheck(self):
        self.pipe.receive.return_value = [engine.BOOTSTRAP, "launch other-utility"]
        self.job.members.side_effect = [{17}, {17}, set(), set()]
        self.job.terminate.side_effect = OSError("private-path")
        with self.assertRaises(ExceptionGroup):
            self.run_control()
        report = self.failure("starting")
        self.assertEqual(report["failures"], ["unreviewed child process", "OSError"])
        self.assertEqual(report["remainingBeforeCleanup"], [17])
        self.assertEqual(report["remainingAfterCleanup"], [])
        self.job.terminate.assert_called_once()
        self.pipe.command.assert_not_called()

    def test_the_same_denied_launch_is_tied_to_its_actual_protocol_phase(self):
        members = [
            {"role": "browser", "pid": 17, "integrityRid": 8192},
            {"role": "renderer", "pid": 18, "restricted": True, "integrityRid": 0},
            {"role": "gpu-process", "pid": 19, "restricted": True, "integrityRid": 4096},
            {"role": "utility", "pid": 20, "service": engine.SERVICE, "sandbox": "network",
             "integrityRid": 4096, "appContainer": True, "containerSid": "container", "lpac": True},
        ]

        def timeline(_job, _runtime, _started, record):
            record["jobTimeline"] = {"processes": members}
            return nullcontext()

        self.mocks["JobTimeline"].side_effect = timeline
        self.mocks["window_receipt"].return_value = {}
        self.mocks["loaded_libraries"].return_value = []
        self.mocks["observe_members"].return_value = members
        self.mocks["frame"].return_value = True
        blank = [engine.BOOTSTRAP, "profile-ready", "window 1", "blank"]
        for phase, replies, commands in (
            ("checking", [], [b"H"]),
            ("loading", [["heartbeat"]], [b"H", b"F"]),
            ("closing", [["heartbeat"], ["loaded", "script-ready"]], [b"H", b"F", b"Q"]),
        ):
            with self.subTest(phase=phase):
                self.output = self.root / phase
                self.pipe.command.reset_mock()
                self.pipe.receive.side_effect = [blank, *replies, ["launch other-decoder"]]
                with self.assertRaisesRegex(ValueError, "unreviewed child"):
                    self.run_control()
                report = self.failure(phase)
                self.assertEqual(report["events"][-1]["event"], "launch other-decoder")
                self.assertEqual(self.pipe.command.mock_calls, [call(command) for command in commands])

    def test_failed_receipt_publication_preserves_both_errors_and_no_final_file(self):
        self.mocks["verify_for_launch"].side_effect = ValueError("image identity mismatch")
        with patch.object(Path, "replace", side_effect=OSError("disk error")):
            with self.assertRaises(ExceptionGroup) as caught:
                self.run_control()
        self.assertEqual([str(error) for error in caught.exception.exceptions],
                         ["image identity mismatch", "disk error"])
        self.assertFalse((self.output / "engine.json").exists())
        partial = json.loads((self.output / "engine.partial").read_bytes())
        self.assertFalse(partial["passed"])
        self.assertEqual(partial["phase"], "verify-runtime")

    def test_unexpected_client_event_has_no_raw_text_in_the_receipt(self):
        self.pipe.receive.return_value = [engine.BOOTSTRAP, "launch private-path"]
        with self.assertRaisesRegex(ValueError, "unexpected CEF client event"):
            self.run_control()
        report = self.failure("starting")
        self.assertEqual([entry["event"] for entry in report["events"]], [engine.BOOTSTRAP])
        self.pipe.command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
