"""Verify the supervisor's refusal rules with synthetic process observations."""
import os
from pathlib import Path
import re
import sys
import time
import unittest
from unittest.mock import MagicMock, call, patch

if sys.platform == "win32":
    from candidate import EXE
    from engine import BOOTSTRAP, check_sandbox, exercise, observe_members
    from job_timeline import reviewed_switches
    from service_labels import REFUSED_SERVICES, UNKNOWN_LAUNCHES
    from win_process import Job, LocalPipe


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class SupervisorTests(unittest.TestCase):
    def setUp(self):
        self.observed = [
            {"role": "browser", "restricted": False, "appContainer": False, "integrityRid": 8192},
            {"role": "renderer", "restricted": True, "appContainer": False, "integrityRid": 0},
            {"role": "gpu-process", "restricted": True, "appContainer": False, "integrityRid": 4096},
            {"role": "utility", "restricted": False, "appContainer": True, "integrityRid": 4096,
             "sandbox": "network", "service": "network.mojom.NetworkService", "containerSid": "network-sid",
             "lpac": True},
        ]
        for pid, item in enumerate(self.observed, start=333):
            item["pid"] = pid

    def test_live_census_queries_only_pinned_members_and_rejects_retirement(self):
        job = MagicMock(pid=53)
        job.members.return_value = {53}
        runtime = Path.cwd().resolve()
        with patch("engine.open_member", side_effect=ValueError("not a member")), \
                patch("engine.psutil.Process") as process:
            with self.assertRaisesRegex(ValueError, "not a member"):
                observe_members(job, runtime)
            process.assert_not_called()
        for samples in ([0], [None, 0], [None, None]):
            with self.subTest(samples=samples), patch("engine.open_member", return_value=89), \
                    patch("engine.psutil.Process") as process, patch("engine.token_evidence", return_value={}), \
                    patch("engine.process_status", side_effect=samples), patch("engine.close") as release:
                app = process.return_value
                app.exe.return_value = str(runtime / EXE)
                app.cmdline.return_value = [EXE]
                app.environ.return_value = {"USERPROFILE": "private"}
                app.ppid.return_value = os.getpid()
                if samples[-1] is None:
                    receipt = observe_members(job, runtime)
                    self.assertEqual(receipt[0]["pid"], job.pid)
                    self.assertNotIn("USERPROFILE", receipt[0])
                    self.assertNotIn("private", receipt[0].values())
                else:
                    with self.assertRaisesRegex(ValueError, "exited"):
                        observe_members(job, runtime)
                    if len(samples) == 1:
                        process.assert_not_called()
                release.assert_called_once_with(89)

    def test_empty_job_and_unconnected_pipe_cannot_release_content(self):
        with Job() as job, LocalPipe() as pipe:
            self.assertEqual(job.members(), set())
            self.assertEqual(pipe.receive(1234), [])
            with self.assertRaises(ValueError):
                pipe.command(b"F")

    def test_effective_restrictions_required_even_with_correct_role_names(self):
        check_sandbox(self.observed, "network-sid")
        for change in ({"integrityRid": 8192}, {"restricted": False}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_sandbox([self.observed[0], {**self.observed[1], **change}, *self.observed[2:]], "network-sid")

    def test_missing_gpu_or_renderer_and_unknown_roles(self):
        for removed in self.observed[:3]:
            with self.subTest(removed=removed), self.assertRaises(ValueError):
                check_sandbox([item for item in self.observed if item != removed], "network-sid")
        with self.assertRaises(ValueError):
            check_sandbox([*self.observed, {"role": "unknown"}], "network-sid")

    def test_wrong_network_container_or_service_cannot_pass_by_role_alone(self):
        with self.assertRaises(ValueError):
            check_sandbox(self.observed, "different")
        with self.assertRaises(ValueError):
            check_sandbox(self.observed[:-1], "network-sid")
        for change in [{"lpac": False}, {"lpac": None}, {"lpacProbeError": 5}]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_sandbox([*self.observed[:-1], {**self.observed[-1], **change}], "network-sid")
        self.observed[-1].update(appContainer=False, restricted=True)
        with self.assertRaises(ValueError):
            check_sandbox(self.observed, "network-sid")

    def test_duplicate_owner_and_unreviewed_utilities_are_rejected(self):
        storage = {"role": "utility", "sandbox": "service", "service": "storage.mojom.StorageService",
                   "restricted": True, "integrityRid": 0, "appContainer": False}
        check_sandbox([*self.observed, storage], "network-sid")
        for extra in (self.observed[0], self.observed[2], self.observed[3],
                      {**storage, "service": "unrecognized"}, {**storage, "sandbox": "none"},
                      {**storage, "integrityRid": 4096}, {**self.observed[1], "integrityRid": 4096}):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                check_sandbox([*self.observed, extra], "network-sid")

    def test_refused_service_names_match_the_client_and_never_authorize_a_launch(self):
        text = Path(__file__).with_name("qa_services.h").read_text("utf8")
        names = re.findall(r'\{"([\w.]+)", "launch other-([a-z-]+)"\}', text)
        self.assertEqual(len(names), len(REFUSED_SERVICES))
        self.assertEqual(dict(names), REFUSED_SERVICES)
        for name, label in names:
            with self.subTest(service=name):
                tag = "launch other-" + label
                self.assertIn(tag, UNKNOWN_LAUNCHES)
                role = reviewed_switches(["--type=utility", "--utility-sub-type=" + name,
                                          "--service-sandbox-type=service", "--arbitrary=private"])
                self.assertEqual(role, {"role": "utility", "service": name, "sandbox": "service"})
                extra = {**role, "restricted": True, "integrityRid": 0, "appContainer": False, "pid": 520}
                with self.assertRaisesRegex(ValueError, "unreviewed utility"):
                    check_sandbox([*self.observed, extra], "network-sid")
                with self.assertRaisesRegex(ValueError, "unreviewed child"):
                    self.drive([[BOOTSTRAP, tag, "profile-ready", "window 1", "blank"]], [None])
                self.pipe.command.assert_not_called()
                with self.assertRaisesRegex(ValueError, "unreviewed utility in Job history"):
                    self.drive([[BOOTSTRAP, "profile-ready", "window 1", "blank"]], [None],
                               history={"processes": [*self.observed, {**extra, "exitCode": 0}]})
                self.pipe.command.assert_not_called()

    def drive(self, events, exits, mode="window", observations=None, history=None):
        job = MagicMock(pid=333)
        job.exit_status.side_effect = exits
        pipe = MagicMock()
        self.pipe = pipe
        pipe.receive.side_effect = events
        receipts = {"events": [], "expectedNetworkSid": "network-sid", "pid": job.pid, "mode": mode}
        receipts["jobTimeline"] = history if history is not None else {"processes": self.observed}
        with patch("engine.window_receipt", return_value={}), \
                patch("engine.loaded_libraries", return_value=[]), \
                patch("engine.observe_members", side_effect=observations or [self.observed] * 3), \
                patch("engine.frame", return_value=True):
            exercise(job, pipe, Path("runtime"), Path("output"), mode, receipts, time.monotonic())
        return job, receipts

    def test_complete_exit_drains_final_receipt_and_keeps_release_order(self):
        job, receipt = self.drive([[BOOTSTRAP, "profile-ready", "window 1", "blank"], ["heartbeat"], ["script-ready", "loaded"],
                                   ["closed"], ["shutdown"]], [None, None, None, 0])
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F"), call(b"Q")])
        self.assertEqual(receipt["events"][-1]["event"], "normal-exit")
        job.wait_empty.assert_called_once()
        job.terminate.assert_not_called()

    def test_unsandboxed_and_early_events_never_receive_release(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        for early in (["loaded"], ["window 1"], [*blank, "script-ready"],
                      [BOOTSTRAP, BOOTSTRAP], ["bootstrap different"], ["shutdown"]):
            with self.subTest(event=early), self.assertRaises(ValueError):
                self.drive([early], [None])
            self.pipe.command.assert_not_called()
        with self.assertRaisesRegex(ValueError, "network service"):
            self.drive([blank], [None], observations=[self.observed[:-1]])
        self.pipe.command.assert_not_called()

    def test_missing_shutdown_or_lost_isolation_cannot_pass(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        ready = ["script-ready", "loaded"]
        with self.assertRaisesRegex(ValueError, "unexpected bootstrap exit"):
            self.drive([blank, ["heartbeat"], ready, ["closed"], []], [None, None, None, 0])
        with self.assertRaisesRegex(ValueError, "network service"):
            self.drive([blank, ["heartbeat"], ready], [None] * 3, observations=[self.observed, self.observed, self.observed[:-1]])
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F")])

    def test_installation_copy_requires_live_and_historical_install_access(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        authorized = [*self.observed[:-1], {**self.observed[-1], "installCapability": True}]
        with self.assertRaisesRegex(ValueError, "installation capability"):
            self.drive([blank], [None], "install-window", [authorized])
        self.pipe.command.assert_not_called()
        self.observed[-1]["installCapability"] = True
        missing = [*self.observed[:-1], {**self.observed[-1], "installCapability": False}]
        with self.assertRaisesRegex(ValueError, "installation capability"):
            self.drive([blank, ["heartbeat"]], [None] * 2, "install-window", [authorized, missing])
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H")])
        _, receipt = self.drive([blank, ["heartbeat"], ["loaded", "script-ready"], ["closed"], ["shutdown"]],
                                [None, None, None, 0], "install-window")
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F"), call(b"Q")])
        self.assertEqual(receipt["events"][-1]["event"], "normal-exit")

    def test_additional_utility_diagnostics_do_not_authorize_the_launch(self):
        for label in ("audio", "proxy", "decoder", "video", "tracing", "device", "utility", "unknown"):
            with self.assertRaisesRegex(ValueError, "unreviewed child"):
                self.drive([[BOOTSTRAP, "launch other-" + label]], [None], "install-window")
            self.pipe.command.assert_not_called()

    def test_prepared_profile_is_a_deny_only_control_with_no_early_release(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        job, receipt = self.drive([blank], [None], "registered-deny")
        self.pipe.command.assert_not_called()
        job.terminate.assert_called_once()
        self.assertEqual(receipt["events"][-1]["event"], "denied-before-fixture")
        self.observed[-1].update(sandbox="none", appContainer=False, integrityRid=8192)
        with self.assertRaisesRegex(ValueError, "network service"):
            self.drive([blank], [None], "registered-deny")
        self.pipe.command.assert_not_called()

    def test_interrupted_and_denied_controls_stop_in_the_required_phase(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        job, receipt = self.drive([blank], [None], "deny")
        self.pipe.command.assert_not_called()
        job.terminate.assert_called_once()
        self.assertEqual(receipt["events"][-1]["event"], "denied-before-fixture")
        job, receipt = self.drive([blank, ["heartbeat"], ["loaded", "script-ready"]], [None] * 3, "stop")
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F")])
        job.terminate.assert_called_once()
        self.assertEqual(receipt["events"][-1]["event"], "forced-exit")

    def test_real_profile_and_one_response_per_heartbeat_are_required(self):
        blank = [BOOTSTRAP, "launch gpu", "profile-ready", "window 1", "blank"]
        for bad in ([BOOTSTRAP, "window 1", "blank"], [BOOTSTRAP, "profile-error 3"],
                    [BOOTSTRAP, "profile-ready", "profile-ready"], [*blank, "heartbeat"]):
            with self.assertRaises(ValueError):
                self.drive([bad], [None])
            self.pipe.command.assert_not_called()
        for response in (["heartbeat", "heartbeat"], ["script-ready"], ["heartbeat-expired"]):
            with self.assertRaises(ValueError):
                self.drive([blank, response], [None, None])
            self.pipe.command.assert_called_once_with(b"H")
        with self.assertRaisesRegex(ValueError, "network service"):
            self.drive([blank, ["heartbeat"]], [None, None],
                       observations=[self.observed, self.observed[:-1]])
        self.pipe.command.assert_called_once_with(b"H")

    def test_explicitly_unsandboxed_service_is_rejected(self):
        self.observed[-1]["sandbox"] = "none"
        with self.assertRaises(ValueError):
            check_sandbox(self.observed, "network-sid")

    def test_a_replacement_service_cannot_hide_an_unsandboxed_start(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        for history in [
            {"processes": [{**self.observed[-1], "sandbox": "none", "exitCode": 0}]},
            {"processes": [{**self.observed[-1], "service": "unknown"}]},
            {"processes": [{**self.observed[-1], "lpac": False}]},
            {"processes": [{**self.observed[-1], "lpacProbeError": "AccessDenied"}]},
            {"processes": [{**self.observed[-1], "containerSid": "not-the-package"}]},
            {"processes": [{"exitCode": 0xC0000135}]},
            {"processes": [{**self.observed[1], "exitCode": 0xC0000135}]},
            {"processes": [{**self.observed[2], "sampleError": "AccessDenied"}]},
            {"processes": [{"role": "unknown", "integrityRid": 0}]},
            {"readerError": "OSError"}, {"truncated": True}, {"unmatchedExits": 1},
        ]:
            retired = [{"exitCode": 0, **row, "pid": 510 + i} for i, row in enumerate(history.get("processes", []))]
            history = {**history, "processes": [*self.observed, *retired]}
            with self.subTest(history=history), self.assertRaisesRegex(ValueError, "Job"):
                self.drive([blank], [None], history=history)
            self.pipe.command.assert_not_called()
        for line in ["blank", "launch other", "launch unverified-network"]:
            with self.assertRaises(ValueError):
                self.drive([[*blank, line]], [None])
            self.pipe.command.assert_not_called()

    def test_replaced_renderer_gpu_and_storage_must_also_have_restricted_startup_tokens(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        storage = {**self.observed[1], "role": "utility", "service": "storage.mojom.StorageService",
                   "sandbox": "service"}
        for process in [self.observed[1], self.observed[2], storage]:
            for wrong in [{"restricted": False}, {"integrityRid": 8192}]:
                retired = {**process, "pid": 500, "exitCode": 0, **wrong}
                with self.subTest(retired=retired), self.assertRaisesRegex(ValueError, "Job"):
                    self.drive([blank, ["heartbeat"]], [None, None],
                               history={"processes": [*self.observed, retired]})
                self.pipe.command.assert_not_called()

    def test_missing_reused_or_misclassified_job_members_cannot_authorize_the_fixture(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        for processes in [
            [], self.observed[:-1], [*self.observed, self.observed[1]],
            [*self.observed, {**self.observed[0], "pid": 504}],
            [*self.observed, {**self.observed[0], "pid": 505, "role": "host"}],
            [self.observed[0], {**self.observed[1], "role": "gpu-process"}, *self.observed[2:]],
            [self.observed[0], {**self.observed[1], "exitCode": 0}, *self.observed[2:]],
        ]:
            with self.subTest(processes=processes), self.assertRaisesRegex(ValueError, "Job"):
                self.drive([blank, ["heartbeat"]], [None, None], history={"processes": processes})
            self.pipe.command.assert_not_called()

    def test_a_new_process_between_heartbeat_and_release_requires_its_own_observation(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        replaced = [self.observed[0], {**self.observed[1], "pid": 624}, *self.observed[2:]]
        with self.assertRaisesRegex(ValueError, "Job"):
            self.drive([blank, ["heartbeat"]], [None, None], observations=[self.observed, replaced])
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H")])

    def test_before_and_after_release_checks_distinguish_a_retired_child_from_a_missing_one(self):
        blank = [BOOTSTRAP, "profile-ready", "window 1", "blank"]
        retired = {**self.observed[1], "pid": 523, "integrityRid": 4096, "exitCode": 0}
        history = {"processes": [*self.observed, retired]}
        self.drive([blank, ["heartbeat"], ["script-ready", "loaded"], ["closed", "shutdown"], []],
                   [None, None, None, 0], history=history)
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F"), call(b"Q")])
        del retired["exitCode"]
        with self.assertRaisesRegex(ValueError, "without exit status"):
            self.drive([blank], [None], history=history)
        self.pipe.command.assert_not_called()
        changed = [*self.observed, {**self.observed[1], "pid": 581}]
        with self.assertRaisesRegex(ValueError, "Job history"):
            self.drive([blank, ["heartbeat"], ["loaded", "script-ready"]], [None] * 3,
                       observations=[self.observed, self.observed, changed])
        self.assertEqual(self.pipe.command.mock_calls, [call(b"H"), call(b"F")])

    def test_shutdown_order_and_uniqueness_hold_across_the_last_pipe_read(self):
        startup = [[BOOTSTRAP, "profile-ready", "window 1", "blank"],
                   ["heartbeat"], ["loaded", "script-ready"]]
        for tail in [
            [["shutdown"], ["closed"]], [["closed"], ["closed", "shutdown"]],
            [["closed", "shutdown"], ["shutdown"]], [[], ["shutdown", "closed"]],
        ]:
            with self.subTest(tail=tail), self.assertRaisesRegex(ValueError, "client shutdown"):
                self.drive([*startup, *tail], [None, None, None, 0])


if __name__ == "__main__":
    unittest.main()
