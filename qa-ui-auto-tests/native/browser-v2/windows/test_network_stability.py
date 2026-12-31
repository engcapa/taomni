"""NetworkService must respond through the same sandboxed PID until shutdown."""
from copy import deepcopy
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

from candidate import CLIENT, EXE, VERSION
from engine_protocol import BOOTSTRAP, check_history, check_sandbox
from network_stability import check_complete, observe_service
from probe_modes import SDK_CONTAINER, SDK_DIRECT, SDK_NETWORK, SDK_OSR, SDK_SERVICE, validate_modes
from service_labels import NETWORK

if sys.platform == "win32":
    from engine import exercise


def access_sample():
    return {
        **{name: {"read": True, "rx": True, "modify": False}
           for name in ("installation", EXE, CLIENT, "chrome_elf.dll", "libcef.dll", "startup", "dictionaries")},
        **{name: {"read": False, "rx": False, "modify": False}
           for name in ("owner", "profile", "localState")},
    }


def snapshot():
    return [
        {"pid": 300, "role": "browser", "integrityRid": 8192},
        {"pid": 301, "role": "gpu-process", "integrityRid": 4096, "restricted": True},
        {"pid": 302, "role": "renderer", "integrityRid": 0, "restricted": True},
        {"pid": 303, "role": "utility", "integrityRid": 4096, "service": NETWORK, "sandbox": "network",
         "lpac": True, "appContainer": True, "containerSid": "expected", "installCapability": True},
    ]


def control():
    return {"mode": SDK_NETWORK, "purpose": "sdk-blank-only", "releaseEligible": False, "cef": VERSION,
            "pid": 300, "events": [], "expectedNetworkSid": "expected",
            "installationAccess": {"capability": "lpacChromeInstallFiles"},
            "jobTimeline": {"processes": snapshot()}}


class NetworkPolicyTests(unittest.TestCase):
    def test_no_signed_entry_point(self):
        for mode in (SDK_NETWORK, SDK_CONTAINER, SDK_SERVICE, SDK_OSR, SDK_DIRECT):
            with self.assertRaisesRegex(ValueError, "invalid modes"):
                validate_modes([mode])

    def test_standard_appcontainer_is_a_separate_requested_and_observed_policy(self):
        record = control()
        record["mode"] = SDK_CONTAINER
        history = record["jobTimeline"]["processes"]
        with self.assertRaisesRegex(ValueError, "standard AppContainer"):
            observe_service(record, snapshot())
        history[-1].update(lpac=False, packageAccess={
            "allApplications": True, "restrictedApplications": True, "lpac": False,
        })
        live = deepcopy(history)
        self.assertEqual(observe_service(record, live), 303)
        with self.assertRaisesRegex(ValueError, "low-privilege"):
            check_sandbox(live, "expected")
        with self.assertRaisesRegex(ValueError, "unverified network"):
            check_history(record)
        for field in [{"lpac": True}, {"lpacProbeError": 5}, {"appContainer": False},
                      {"integrityRid": 8192}, {"containerSid": "wrong"}, {"sandbox": "none"},
                      {"installCapability": False}, {"packageAccess": {}},
                      {"packageAccess": {**live[-1]["packageAccess"], "allApplications": False}}]:
            for target in (live, history):
                with self.subTest(field=field, live=target is live):
                    previous = target[-1]
                    target[-1] = {**previous, **field}
                    with self.assertRaises(ValueError):
                        observe_service(record, live)
                    target[-1] = previous

    def test_census_and_early_history_are_both_required(self):
        self.assertEqual(observe_service(control(), snapshot()), 303)
        for changed in [{"lpac": False}, {"integrityRid": 8192}, {"containerSid": "other"},
                        {"sandbox": "none"}, {"installCapability": False}, {"pid": 305}]:
            for historical in [True, False]:
                with self.subTest(changed=changed, historical=historical):
                    record = control()
                    live = snapshot()
                    target = record["jobTimeline"]["processes"] if historical else live
                    target[-1].update(changed)
                    with self.assertRaises(ValueError):
                        observe_service(record, live)
        record = control()
        record["jobTimeline"]["processes"].append({**snapshot()[-1], "pid": 304, "exitCode": 0})
        with self.assertRaisesRegex(ValueError, "replaced"):
            observe_service(record, snapshot())


@unittest.skipUnless(sys.platform == "win32", "Windows job supervisor")
class NetworkCheckTests(unittest.TestCase):
    def drive(self, *, changes=None, replies=None, fail_at=None, service=False, offscreen=False):
        self.record = {**control(), **(changes or {})}
        self.pipe = MagicMock()
        job = MagicMock(pid=300)
        initial = [BOOTSTRAP, "launch gpu", "launch network", "profile-ready", "window 350",
                   "launch renderer", "blank"]
        close = ["network-complete", "closed"]
        if offscreen:
            self.record.update(mode=SDK_DIRECT if offscreen == SDK_DIRECT else SDK_OSR, startupDirectoryIntact=True)
            gpu, network = self.record["jobTimeline"]["processes"][1::2]
            gpu.update(angle="d3d11", gpuDirectoryCharacters=92, graphicsModules=["d3d11.dll", "dxgi.dll"])
            if self.record["mode"] == SDK_OSR:
                gpu.update(angle="d3d11on12")
                gpu["graphicsModules"].extend(["d3d11on12.dll", "d3d12.dll"])
            network.update(isolatedStartup=True, lpac=False, directoryAccess=access_sample(), packageAccess={
                "allApplications": True, "restrictedApplications": True, "lpac": False,
            })
            initial = [BOOTSTRAP, "launch gpu", "launch network", "profile-ready",
                       "offscreen", "launch renderer", "frame blank", "blank"]
        if service:
            self.record["mode"] = SDK_SERVICE
            self.record["jobTimeline"]["processes"] = [snapshot()[0], snapshot()[-1]]
            self.record["jobTimeline"]["processes"][-1].update(lpac=False, packageAccess={
                "allApplications": True, "restrictedApplications": True, "lpac": False,
            })
            initial = [BOOTSTRAP, "launch network", "profile-ready", "service-ready"]
            close = ["network-complete"]
        batches = [initial, *([[f"network-reply {n}"] for n in range(1, 6)] if replies is None else replies),
                   close, ["shutdown"]]
        self.now = 0.0

        def receive(pid):
            self.assertEqual(pid, 300)
            self.now += 1
            return batches.pop(0)

        self.pipe.receive.side_effect = receive
        job.exit_status.side_effect = lambda: 0 if len(batches) == 1 else None
        scans = [deepcopy(self.record["jobTimeline"]["processes"]) for _ in range(6)]
        if fail_at is not None:
            scans[fail_at][-1]["lpac"] = False
        clock = SimpleNamespace(monotonic=lambda: self.now, sleep=lambda _: None)
        def paint(cwd, output, record, name):
            self.assertEqual(name, "blank")
            record["offscreenFrames"] = {name: "a" * 64}

        with patch("engine.time", clock), patch("engine.window_receipt", return_value={}), \
                patch("engine.check_directory"), patch("engine.receive", side_effect=paint), \
                patch("engine.loaded_libraries", return_value=[]), \
                patch("engine.observe_members", side_effect=scans):
            exercise(job, self.pipe, Path("runtime"), Path("output"), self.record["mode"], self.record, 0.0)
        job.terminate.assert_not_called()
        job.wait_empty.assert_called_once()
        self.record["jobTimeline"]["processes"][-1]["exitCode"] = 0
        check_complete(self.record)
        self.pipe.command.assert_not_called()

    def test_service_only_cannot_claim_a_browser_or_skip_shutdown(self):
        self.drive(service=True)
        self.assertNotIn("blank", self.record)
        self.assertNotIn("window", self.record)
        self.assertEqual(self.record["networkPids"], [303] * 6)
        for signal in ("window 123", "blank", "service-ready", "closed", "shutdown", "launch renderer"):
            with self.subTest(signal=signal), self.assertRaises(ValueError):
                self.drive(service=True, replies=[[signal], *[[f"network-reply {n}"] for n in range(1, 6)]])

    def test_blank_only_network_control_never_sends_a_command(self):
        self.drive()
        self.assertEqual(self.record["networkPids"], [303] * 6)
        self.assertEqual(self.record["events"][-1]["event"], "normal-exit")
        for changes in [{"purpose": "signed"}, {"releaseEligible": True}, {"installationAccess": {}},
                        {"cef": "wrong"}]:
            with self.assertRaisesRegex(ValueError, "isolated SDK"):
                self.drive(changes=changes)
            self.pipe.receive.assert_not_called()

    def test_no_early_shutdown_forged_reply_or_lost_isolation(self):
        for replies in [[], [["network-reply 2"]], [["network-reply 1"]] * 2,
                        [["network-error"]], [["loaded"]], [["launch network"]], [["launch gpu"]],
                        [["network-reply 1"], ["launch unverified-network"]]]:
            with self.subTest(replies=replies), self.assertRaises(ValueError):
                self.drive(replies=replies)
            self.pipe.command.assert_not_called()
        for index in range(6):
            with self.assertRaisesRegex(ValueError, "low-privilege"):
                self.drive(fail_at=index)
            self.pipe.command.assert_not_called()

    def test_direct_d3d11_requires_its_own_blank_and_five_replies(self):
        self.drive(offscreen=SDK_DIRECT)
        self.assertEqual(self.record["mode"], SDK_DIRECT)
        self.assertEqual(self.record["networkPids"], [303] * 6)
        self.assertEqual(self.record["blank"][1]["angle"], "d3d11")
        with self.assertRaises(ValueError):
            check_complete({**self.record, "offscreenFrames": {}})

    def test_offscreen_diagnostic_cannot_release_a_document(self):
        self.drive(offscreen=True)
        self.assertEqual(self.record["networkPids"], [303] * 6)
        for field in ({"offscreenFrames": {}}, {"offscreenFrames": {"blank": "x", "page": "y"}},
                      {"startupDirectoryIntact": False}):
            with self.assertRaises(ValueError):
                check_complete({**self.record, **field})
        for event in ("frame page", "loaded", "script-ready", "launch gpu"):
            with self.subTest(event=event), self.assertRaises(ValueError):
                self.drive(offscreen=True, replies=[[event]])
            self.pipe.command.assert_not_called()

    def test_abnormal_or_unobserved_exit_and_collapsed_timing_fail(self):
        self.drive()
        for code in [None, 0x80000003, 92]:
            record = deepcopy(self.record)
            record["jobTimeline"]["processes"][-1]["exitCode"] = code
            with self.assertRaises(ValueError):
                check_complete(record)
        for event in self.record["events"]:
            if event["event"] == "network-reply 5":
                event["ms"] -= 3000
        with self.assertRaisesRegex(ValueError, "sequence"):
            check_complete(self.record)
