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
    from candidate import PIN, VERSION


@unittest.skipUnless(sys.platform == "win32", "Windows supervisor only")
class FailureReceiptTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.package = SimpleNamespace(directory=self.root / "plugins/qa/versions/current",
                                       root=self.root, digest="a" * 64,
                                       proof={"cef": VERSION, "distributionSha256": PIN.digest})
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

    def test_pairing_starts_after_permissions_and_closes_on_final_trust_failure(self):
        pairing = MagicMock()
        calls = MagicMock()
        calls.attach_mock(self.mocks["authorize_installation_copy"], "access")
        calls.attach_mock(pairing, "pair")
        calls.attach_mock(self.mocks["verify_for_launch"], "verify")
        self.mocks["verify_for_launch"].side_effect = PermissionError("private-path")
        with self.assertRaises(PermissionError):
            engine.run_engine(self.package, self.runtime, self.output, "install-ac12-workbench",
                              sources=self.sources, pairing=pairing)
        self.assertEqual([item[0] for item in calls.mock_calls],
                         ["access", "pair", "pair().__enter__", "verify", "pair().__exit__"])
        self.failure("verify-runtime")
        self.mocks["Job"].assert_not_called()

    def test_failed_pairing_has_a_receipt_without_launching_or_exposing_a_code(self):
        with self.assertRaises(TimeoutError):
            engine.run_engine(self.package, self.runtime, self.output, "install-workbench",
                              sources=self.sources, pairing=MagicMock(side_effect=TimeoutError("private-path")))
        self.failure("pair-workbench")
        self.mocks["Job"].assert_not_called()
        self.mocks["verify_for_launch"].assert_not_called()

    def test_only_workbench_modes_accept_and_require_pairing(self):
        for mode, factory in (("install-ac12-workbench", None), ("install-osr", MagicMock())):
            with self.assertRaisesRegex(ValueError, "pairing scope"):
                engine.run_engine(self.package, self.runtime, self.output, mode,
                                  sources=self.sources, pairing=factory)
        self.mocks["authorize_installation_copy"].assert_not_called()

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

    def mock_census(self):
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

    def test_the_same_denied_launch_is_tied_to_its_actual_protocol_phase(self):
        self.mock_census()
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

    def test_late_initial_heartbeat_preserves_the_timeout_and_runs_independent_cleanup(self):
        self.mock_census()
        now = 10.0

        def receive(_pid):
            nonlocal now
            if not self.pipe.command.called:
                return [engine.BOOTSTRAP, "profile-ready", "window 1", "blank"]
            now = 13.0
            return ["heartbeat"]

        self.mocks["capture_failure"].side_effect = PermissionError("private-path")
        self.job.members.side_effect = [{17}, {17}, set(), set()]
        self.pipe.receive.side_effect = receive
        clock = SimpleNamespace(monotonic=lambda: now, sleep=lambda _: None)
        with patch.object(engine, "time", clock), self.assertRaises(ExceptionGroup):
            self.run_control()
        report = self.failure("checking")
        self.assertEqual(report["failures"], ["CEF UI heartbeat did not return", "PermissionError"])
        self.assertEqual(report["remainingBeforeCleanup"], [17])
        self.assertEqual(report["remainingAfterCleanup"], [])
        self.assertNotIn("release", report)
        self.pipe.command.assert_called_once_with(b"H")
        self.job.terminate.assert_called_once()

    def test_overdue_job_observer_cannot_launch_and_cleanup_is_still_checked(self):
        now = 0.0

        def install():
            nonlocal now
            now = 25.0

        self.mocks["JobTimeline"].return_value.__enter__.side_effect = install
        with patch.object(engine, "time", SimpleNamespace(monotonic=lambda: now)), \
                self.assertRaisesRegex(TimeoutError, "control timeout during launch"):
            self.run_control()
        self.job.launch.assert_not_called()
        self.assertEqual(self.failure("launch")["remainingAfterCleanup"], [])

    def test_success_is_not_published_after_any_late_post_exit_check(self):
        for point, phase in [("exercise", "cleanup"), ("check_history", "verify-job"),
                             ("profile_observation", "verify-profile"), ("check_tree", "verify-code"),
                             ("copy_logs", "collect-logs"), ("within-budget", "completed")]:
            now = 10.0

            def delay(name):
                def delayed(*_args):
                    nonlocal now
                    if name == point:
                        now = 35.0
                    elif name == "copy_logs" and point == "within-budget":
                        now = 34.999
                    if name == "profile_observation":
                        return {"requested": True, "defaultCreated": True, "stateBesideExecutable": False}
                return delayed

            self.output = self.root / point
            with self.subTest(point=point), patch.object(engine, "time", SimpleNamespace(monotonic=lambda: now)), \
                    patch.object(engine, "exercise", side_effect=delay("exercise")), \
                    patch.object(engine, "check_history", side_effect=delay("check_history")), \
                    patch.object(engine, "check_tree", side_effect=delay("check_tree")), \
                    patch.object(engine, "profile_observation", side_effect=delay("profile_observation")), \
                    patch.object(engine, "copy_logs", side_effect=delay("copy_logs")) as logs:
                if point == "within-budget":
                    self.run_control()
                    record = json.loads((self.output / "engine.json").read_bytes())
                    self.assertIs(record["passed"], True)
                    self.assertEqual(record["phase"], phase)
                    self.assertEqual(record["controlElapsedMs"], 24999.0)
                else:
                    with self.assertRaisesRegex(TimeoutError, "control timeout"):
                        self.run_control()
                    report = self.failure(phase)
                    self.assertEqual(report["remainingAfterCleanup"], [])
                    self.assertNotIn("controlElapsedMs", report)
                logs.assert_called_once()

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
