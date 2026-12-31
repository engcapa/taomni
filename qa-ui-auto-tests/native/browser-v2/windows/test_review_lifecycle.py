"""Synthetic archives only. No Job, process, signing, installation or Windows trust."""
from __future__ import annotations

from hashlib import sha256
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

from candidate import CLIENT, EXE, PIN, QA_IMAGES, VENDOR, VERSION
from engine_protocol import BOOTSTRAP
from probe_modes import MODES
from review_lifecycle import MAX_RECEIPT, review
from service_labels import NETWORK
from source_evidence import REQUIRED, RUNNER_TYPES, VERIFIERS, controller_digest, source_changes


def save(path: Path, value: dict) -> str:
    data = json.dumps(value, sort_keys=True).encode()
    path.write_bytes(data)
    return sha256(data).hexdigest()


def observation(mode: str, pins: dict, slot: int) -> dict:
    hosted = mode.startswith("host-")
    deny = mode in ("deny", "host-deny", "registered-deny")
    stop = mode in ("stop", "host-stop")
    install = mode == "install-window"
    crash = mode == "host-crash"
    normal = not (deny or stop or crash)
    sid = f"S-1-15-2-11-12-13-14-15-16-{17 + slot}"
    child = 101
    owner = 100 if hosted else child

    def token(pid, role, integrity, **extra):
        return {"pid": pid, "role": role, "appContainer": False, "integrityRid": integrity,
                "restricted": integrity < 8192, **extra}

    children = [
        token(child, "browser", 8192),
        token(102, "renderer", 0),
        token(103, "gpu-process", 4096),
        token(104, "utility", 4096, appContainer=True, containerSid=sid, sandbox="network",
              service=NETWORK, lpac=True, installCapability=install, restricted=False,
              packageAccess={"allApplications": False, "restrictedApplications": True, "lpac": True}),
    ]
    census = [{**row, "parentPid": child if row["pid"] != child else owner if hosted else 91,
               "privateSettingsCleared": True} for row in children]
    history = [token(owner, "host", 8192), *children] if hosted else children
    rows = [{**row, "firstMs": 0, "exitMs": 23, "exitCode": 0 if normal else 92} for row in history]
    rows[-1]["expectedContainer"] = True
    if crash:
        rows[0]["exitCode"] = 94
    absent = {"registered": False, "folder": False}
    present = {"registered": True, "folder": True}
    lifecycle = {"before": absent, "afterExit": present, "afterCleanup": absent, "restored": True,
                 "removeResult": "0x00000000"}
    record = {
        **pins, "mode": mode, "phase": "completed", "passed": True, "controlElapsedMs": 30.0,
        "layout": "small-host" if hosted else "direct", "pid": owner, "expectedNetworkSid": sid,
        "window": {"hwnd": 389, "ownerPid": child, "topLevel": True, "dpi": 144},
        "mapped": sorted([CLIENT, "chrome_elf.dll", "libcef.dll"]), "blank": census,
        "networkProfile": {"observed": True, "requested": True, "defaultCreated": True,
                           "stateBesideExecutable": False, "failedLaunchVersion": None},
        "appContainerLifecycle": lifecycle, "jobTimeline": {"processes": rows},
        "remainingBeforeCleanup": [], "remainingAfterCleanup": [], "codeIntact": True,
    }
    if install or mode == "registered-deny":
        record["createResult"] = "0x00000000"
        lifecycle["beforeProcess"] = present
    if install:
        readers = {key: True for key in [".", EXE, *record["mapped"]]}
        record["installationAccess"] = {
            "verifiedFiles": 237, "capability": "lpacChromeInstallFiles",
            "publicNamesSha256": "d909a15911895e8fd78d09d1fe0839e1a15a1c285545da8b24ee0026aa8165e1",
            "readerRx": {"normal": readers, "low": readers},
        }
    else:
        files = QA_IMAGES | {VENDOR, "icudtl.dat", "resources.pak", "v8_context_snapshot.bin"}
        record["networkCodeAccess"] = {key: {"networkRxOnly": True, "userReadable": True} for key in files}
    events = []
    if hosted:
        events.append("host-child 101")
        record["host"] = {"pid": owner, "parentPid": 91, "childPid": child, "separate": True}
        record["browserPid"] = child
    events += [BOOTSTRAP, "launch gpu", "launch network", "profile-ready", "window 389", "launch renderer", "blank"]
    if deny:
        events.append("denied-before-fixture")
    else:
        record.update(heartbeatMs=[1.4, 2.3], release=census, fixture=census)
        events += ["heartbeat-sent", "heartbeat", "released", "script-ready", "heartbeat-sent",
                   "loaded", "heartbeat", "visible"]
        if stop:
            events.append("forced-exit")
        elif crash:
            events.append("host-crashed-job-empty")
            record["exitCode"] = 94
        else:
            record["exitCode"] = 0
            events += ["closed", "shutdown"]
            if hosted:
                events.append("host-exit 0")
                record["childExitCode"] = 0
            events.append("normal-exit")
    record["events"] = [{"event": name, "ms": index} for index, name in enumerate(events)]
    return record


class LifecycleTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name).resolve() / "candidate-aabbccdd11223344" / "run-1234567890abcdef"
        self.path.mkdir(parents=True)
        inputs = {name: sha256(name.encode()).hexdigest() for name in REQUIRED}
        certificate = "A" * 64
        self.build = save(self.path.parent / "build.json", {
            "platform": "windows-x86_64", "cef": VERSION, "distributionSha256": PIN.digest, "sources": inputs,
            "signing": {"certificateSha256": certificate, "microsoftImage": VENDOR, "qaImages": sorted(QA_IMAGES)},
        })
        current = {**inputs, "engine.py": "0" * 64, "engine_protocol.py": "1" * 64}
        runner = {name: value for name, value in current.items() if Path(name).suffix in RUNNER_TYPES}
        verifiers = {name: "b" * 64 for name in VERIFIERS}
        self.controller = controller_digest(self.build, runner, verifiers)
        self.pins = {"archiveSha256": "d" * 64, "controllerSha256": self.controller, "buildReceiptSha256": self.build}
        self.run = {
            **self.pins, "architecture": "AMD64", "windows": ["11", "10.0.1", "SP0", "Multiprocessor Free"],
            "commit": "f" * 40, "runner": runner, "verifiers": verifiers, "sourcesRechecked": True,
            "platform": {"certificateSha256": certificate, "initial": "untrusted", "trusted": True, "restored": True},
            "passed": True, "sourceChanges": source_changes(inputs, current),
        }
        self.package = {
            "platform": "windows-x86_64", "qaOnly": True, "candidate": self.build, "phase": "finalized",
            "reopened": True, "removed": True, "cleaned": True, "archive": {"sha256": "d" * 64, "bytes": 1234},
            "negativeControls": {"damagedImage": "80096010", "differentIdentity": "Unexpected QA code-signing identity"},
        }
        self.run_path = self.path / "run.json"
        self.package_path = self.path / "package.json"

    def populate(self, *modes):
        save(self.run_path, {**self.run, "modes": modes})
        save(self.package_path, self.package)
        self.engines = []
        for index, mode in enumerate(modes):
            folder = self.path / f"{index:02}-{mode}"
            folder.mkdir()
            engine = folder / "engine.json"
            save(engine, observation(mode, self.pins, index))
            self.engines.append(engine)
            if not mode.endswith("deny"):
                image = Image.new("RGB", (80, 80), (23, 55, 86))
                image.paste((93, 225, 191), (0, 0, 10, 80))
                image.paste((255, 255, 255), (10, 0, 20, 80))
                image.save(folder / "window.png")

    def result(self, status="INCOMPLETE"):
        report = review(self.path, self.build, self.controller)
        self.assertEqual(report["status"], status, report)
        self.assertFalse(report["gateEvaluated"])
        return report

    def test_both_layouts_and_all_four_terminal_states_are_checked_in_their_own_slots(self):
        self.populate(*MODES[:7])
        before = {file: file.read_bytes() for file in self.path.parent.rglob("*") if file.is_file()}
        report = self.result("CONSISTENT")
        self.assertEqual([row["mode"] for row in report["modes"]], list(MODES[:7]))
        self.assertEqual(report["sha256"]["build.json"], self.build)
        for item, path in zip(report["modes"], self.engines, strict=True):
            self.assertEqual(item["sha256"]["engine.json"], sha256(before[path]).hexdigest())
            self.assertEqual("window.png" in item["sha256"], not item["mode"].endswith("deny"))
        self.assertEqual(before, {file: file.read_bytes() for file in self.path.parent.rglob("*") if file.is_file()})

    def test_precreated_deny_only_run_cannot_mix_with_a_normal_run_or_show_any_frame(self):
        self.populate("registered-deny")
        self.result("CONSISTENT")
        save(self.run_path, {**self.run, "modes": ["registered-deny", "window"]})
        self.assertIn("invalidPlan", self.result()["issues"])
        save(self.run_path, {**self.run, "modes": ["registered-deny"]})
        (self.engines[0].parent / "window.png").write_bytes(b"unexpected")
        self.assertIn("window.png", self.result()["modes"][0]["issues"])

    def test_installation_comparison_needs_its_own_access_and_profile_receipts(self):
        self.populate("install-window")
        self.result("CONSISTENT")
        self.reject_fields([
            ("installationAccess.readerRx.low.libcef.dll", False, "codeAccess"),
            ("installationAccess.publicNamesSha256", "0" * 64, "codeAccess"),
            ("installationAccess.verifiedFiles", 236, "codeAccess"),
            ("release.3.installCapability", False, "processes"),
            ("jobTimeline.processes.3.installCapability", False, "processes"),
            ("appContainerLifecycle.beforeProcess.registered", False, "profile"),
        ])

    def reject_fields(self, cases, slot=0):
        path = self.engines[slot]
        original = path.read_bytes()
        for field, value, expected in cases:
            with self.subTest(field=field, value=value):
                item = record = json.loads(original)
                parts = field.split(".")
                while len(parts) > 1 and (not isinstance(item, dict) or ".".join(parts) not in item):
                    key = parts.pop(0)
                    item = item[int(key) if isinstance(item, list) else key]
                item[".".join(parts)] = value
                save(path, record)
                self.assertIn(expected, self.result()["modes"][slot]["issues"])
        path.write_bytes(original)

    def test_nominal_success_cannot_mask_job_window_or_network_evidence_gaps(self):
        self.populate("window")
        self.reject_fields([
            ("phase", "cleanup", "completion"), ("error", "unexpected", "completion"),
            ("lateCommand", {"command": "F", "ms": 25000}, "completion"),
            ("controlElapsedMs", 25000, "protocol"), ("controlElapsedMs", 13, "protocol"),
            ("controlElapsedMs", 20, "processes"), ("controlElapsedMs", False, "protocol"),
            ("failureSnapshot", {}, "completion"), ("mode", "host-window", "modeMismatch"),
            ("archiveSha256", "f" * 64, "engineIdentity"), ("controllerSha256", "0" * 64, "engineIdentity"),
            ("layout", "small-host", "window"), ("window.ownerPid", 404, "window"),
            ("window.hwnd", True, "window"), ("window.topLevel", 1, "window"), ("mapped", [], "window"),
            ("pid", True, "window"), ("host", {}, "window"),
            ("blank.1.restricted", 1, "processes"), ("release.3.lpac", False, "processes"),
            ("release.3.integrityRid", -1, "processes"), ("blank.2.pid", 103.0, "processes"),
            ("release.0.privateSettingsCleared", False, "processes"), ("fixture.1.parentPid", 404, "processes"),
            ("fixture.1.pid", 411, "processes"), ("fixture.3.packageAccess.allApplications", True, "processes"),
            ("jobTimeline.readerError", "OSError", "processes"), ("jobTimeline.processes.0.exitCode", 3, "exit"),
            ("jobTimeline.processes.1.liveAtStop", True, "processes"),
            ("jobTimeline.processes.3.exitCode", 0x80000003, "processes"),
            ("jobTimeline.processes.3.expectedContainer", False, "processes"),
            ("remainingBeforeCleanup", [102], "exit"), ("remainingAfterCleanup", [102], "exit"),
            ("exitCode", False, "exit"), ("codeIntact", False, "codeAccess"),
            ("networkCodeAccess", {}, "codeAccess"), ("networkProfile.failedLaunchVersion", 158, "profile"),
            ("networkProfile.stateBesideExecutable", True, "profile"), ("networkProfile.requested", 1, "profile"),
            ("appContainerLifecycle.restored", False, "profile"), ("appContainerLifecycle.afterCleanup.folder", True, "profile"),
        ])

    def test_protocol_sequence_is_checked_across_startup_fixture_and_shutdown(self):
        self.populate("window")
        self.reject_fields([
            ("events.1.ms", -1, "protocol"), ("events.7.ms", True, "protocol"),
            ("events.3.ms", 0, "protocol"), ("events.0.event", "bootstrap other", "protocol"),
            ("events.2.event", "launch other-utility", "protocol"), ("events.2.event", "launch unverified-network", "protocol"),
            ("events.4.event", "window 392", "protocol"), ("events.6.event", "loaded", "protocol"),
            ("events.7.event", "heartbeat", "protocol"), ("events.9.event", "released-twice", "protocol"),
            ("events.12.event", "script-ready", "protocol"), ("events.13.event", "visible", "protocol"),
            ("events.15.event", "shutdown", "protocol"), ("events.16.event", "closed", "protocol"),
            ("events.17.event", "forced-exit", "protocol"), ("heartbeatMs", [1], "protocol"),
            ("heartbeatMs", [True, 1], "protocol"), ("heartbeatMs", [1, 3000], "protocol"),
            ("heartbeatMs", [1, 0.1], "protocol"),
        ])

    def test_host_requires_independent_ancestry_and_child_exit(self):
        self.populate("host-window")
        self.reject_fields([
            ("host.childPid", 202, "window"), ("host.separate", False, "window"),
            ("host.parentPid", 101, "window"), ("release.0.parentPid", 91, "processes"),
            ("events.0.event", "host-child 404", "protocol"), ("events.18.event", "host-exit 93", "protocol"),
            ("jobTimeline.processes.1.exitCode", 93, "exit"), ("childExitCode", False, "exit"),
        ])

    def test_abnormal_and_denial_controls_cannot_supply_a_normal_exit(self):
        self.populate("stop", "host-crash", "deny")
        self.reject_fields([("events.15.event", "normal-exit", "protocol"), ("exitCode", 0, "exit")])
        self.reject_fields([("events.16.event", "forced-exit", "protocol"), ("exitCode", 0, "exit")], 1)
        self.reject_fields([("events.7.event", "visible", "protocol"), ("release", [], "protocol")], 2)

    def test_independent_pins_bind_the_runner_verifiers_and_signing_identity(self):
        self.populate("window")
        self.assertIn("independentPinsMissing", review(self.path)["issues"])
        for build, controller in [("9" * 64, self.controller), (self.build, "b" * 64)]:
            with self.subTest(build=build):
                result = review(self.path, build, controller)
                self.assertEqual(result["status"], "INCOMPLETE")
                self.assertIn("sourceIdentity", result["issues"])
        base = self.run_path.read_bytes()
        for field, subkey, value in [
            ("runner", "engine.py", "1" * 64), ("verifiers", VERIFIERS[0], "0" * 64),
            ("sourceChanges", "controller", []), ("platform", "certificateSha256", "B" * 64),
        ]:
            with self.subTest(field=field):
                case = json.loads(base)
                case[field][subkey] = value
                save(self.run_path, case)
                self.assertIn("sourceIdentity", self.result()["issues"])
        case = json.loads(base)
        case["runner"]["candidate.py"] = "9" * 64
        self.controller = case["controllerSha256"] = controller_digest(self.build, case["runner"], case["verifiers"])
        save(self.run_path, case)
        self.assertIn("sourceIdentity", self.result()["issues"])

    def test_finalization_is_independent_of_reopen_uninstall_restoration_and_source_recheck(self):
        self.populate("window")
        for key in ("reopened", "removed", "cleaned", "qaOnly", "negativeControls", "candidate"):
            with self.subTest(key=key):
                save(self.package_path, {**self.package, key: False})
                self.assertIn("package", self.result()["issues"])
        save(self.package_path, {**self.package, "archive": {"bytes": 123, "sha256": "e" * 64}})
        self.assertIn("package", self.result()["issues"])
        save(self.package_path, self.package)
        for key in ("trusted", "restored"):
            save(self.run_path, {**self.run, "modes": ["window"], "platform": {**self.run["platform"], key: 1}})
            self.assertIn("platform", self.result()["issues"])
        save(self.run_path, {**self.run, "modes": ["window"], "sourcesRechecked": False})
        self.assertIn("sourceReceiptIncomplete", self.result()["issues"])

    def test_repeated_measurements_require_independent_materializations(self):
        self.populate("window", "window")
        self.result("CONSISTENT")
        self.engines[1].write_bytes(self.engines[0].read_bytes())
        self.assertIn("reusedRuntimeIdentity", self.result()["modes"][1]["issues"])

    def test_a_missing_slot_or_extra_engine_does_not_discard_other_results(self):
        self.populate("window", "host-window", "host-crash")
        self.engines[1].unlink()
        self.assertIn("engine.json:missing", self.result()["modes"][1]["issues"])
        save(self.run_path, {**self.run, "modes": ["window"]})
        result = self.result()
        self.assertIn("unplannedDirectories", result["issues"])
        self.assertTrue(result["modes"][2]["recordedPassed"])
        self.run_path.unlink()
        report = self.result()
        self.assertIn("run.json:missing", report["issues"])
        self.assertEqual(len(report["modes"]), 3)

    def test_failure_causes_survive_partial_publication_and_cleanup_of_survivors(self):
        self.populate("install-window")
        reason = "unreviewed child process"
        engine = self.engines[0]
        record = {
            **self.pins, "mode": "install-window", "phase": "starting", "passed": False,
            "events": [{"ms": 1, "event": "launch other-utility"}, {"ms": 2, "event": "private/path"}],
            "error": reason, "failures": [reason, "PermissionError:5", "C:\\private\\path"],
            "remainingBeforeCleanup": [10, 11], "remainingAfterCleanup": [],
            "lateCommand": {"command": "F", "ms": 25000.05},
            "failureSnapshot": {"censusError": "NoSuchProcess"},
            "clientError": {"phase": "starting", "event": "load-error", "name": "ERR_ABORTED", "code": -3},
            "jobTimeline": {"processes": [{"service": NETWORK, "exitCode": 0x80000003}]},
        }
        save(engine, record)
        engine.with_suffix(".partial").write_bytes(b"unfinished")
        report = self.result("FAILED")
        self.assertNotIn("private", json.dumps(report))
        item = report["modes"][0]
        self.assertIn("engine.partial", item["issues"])
        self.assertEqual(item["error"], reason)
        self.assertEqual(item["failures"], [reason, "PermissionError:5", "<redacted>"])
        self.assertEqual(item["clientError"], record["clientError"])
        self.assertEqual(item["refusedLaunches"], ["launch other-utility"])
        self.assertEqual(item["network"], [{"exitCode": 0x80000003}])
        self.assertEqual(item["censusError"], "NoSuchProcess")
        self.assertEqual([item["remainingBeforeCleanup"], item["remainingAfterCleanup"]], [2, 0])
        self.assertEqual(item["phase"], "starting")
        self.assertEqual(item["lateCommand"], {"command": "F", "ms": 25000.05})

    def test_optional_startup_markers_stay_separate_across_network_restarts(self):
        self.populate("window")
        samples = [
            {"service": NETWORK, "exitCode": 0x80000003, "networkStartup": [
                {"state": "sampled", "utilityMain": True, "childIo": False, "truncated": False, "unavailable": 1},
                {"state": "exited"},
            ]},
            {"service": NETWORK, "networkStartup": [{"state": "unavailable", "error": "private"}]},
            {"service": NETWORK, "networkStartup": [{"state": "sampled", "utilityMain": False, "childIo": True}]},
        ]
        save(self.engines[0], {**self.pins, "mode": "window", "phase": "starting", "passed": False,
                               "error": "unreviewed child process", "failures": ["unreviewed child process"],
                               "jobTimeline": {"processes": samples}})
        result = self.result("FAILED")
        network = result["modes"][0]["network"]
        self.assertEqual(len(network), 3)
        self.assertEqual(network[0]["samples"], samples[0]["networkStartup"])
        self.assertEqual(network[1], {"samples": [{"state": "unavailable"}]})
        self.assertTrue(network[2]["samples"][0]["childIo"])
        self.assertNotIn("private", json.dumps(result))

    def test_legacy_failure_preserves_the_only_available_cause_without_inventing_a_phase(self):
        self.populate("window")
        save(self.run_path, {"modes": ["window", "stop", "deny"], "passed": False})
        save(self.engines[0], {"mode": "window", "passed": False, "error": "utility has no sandbox"})
        report = self.result("FAILED")
        self.assertIn("sourceReceiptIncomplete", report["issues"])
        first, *rest = report["modes"]
        self.assertNotIn("phase", first)
        self.assertEqual(first["error"], "utility has no sandbox")
        self.assertNotIn("failures", first)
        self.assertIn("failureChain", first["issues"])
        self.assertTrue(all(row["issues"] == ["missingMode"] for row in rest))

    def test_duplicate_malformed_oversized_and_nonfinite_receipts_remain_incomplete(self):
        self.populate("window")
        engine = self.engines[0]
        for payload in (b'{"passed":false,"passed":true}', b'{"ms":1e500}', b'{"ms":NaN}', b'[]', b'{}',
                        b'\xff', b'.' * (MAX_RECEIPT + 1)):
            with self.subTest(length=len(payload)):
                engine.write_bytes(payload)
                self.assertTrue(self.result()["modes"][0]["issues"])

    def test_plans_and_paths_are_bounded_and_never_interpreted_as_file_instructions(self):
        self.populate("window")
        self.assertIn("invalidRunDirectory", review(self.path.parent)["issues"])
        for modes in ([], [None], [{}], ["../window"], ["window"] * 11, ["window", "install-window"]):
            with self.subTest(modes=modes):
                save(self.run_path, {**self.run, "modes": modes})
                report = self.result()
                self.assertIn("invalidPlan", report["issues"])
                self.assertEqual([item["directory"] for item in report["modes"]], ["00-window"])

    def test_fixture_bytes_are_checked_and_unpublished_package_and_engine_are_incomplete(self):
        self.populate("window")
        frame = self.engines[0].with_name("window.png")
        before = frame.read_bytes()
        frame.unlink()
        self.assertIn("window.png", self.result()["modes"][0]["issues"])
        frame.write_bytes(b"broken frame")
        self.assertIn("window.png", self.result()["modes"][0]["issues"])
        Image.new("RGB", (80, 80), (23, 55, 86)).save(frame)
        self.assertIn("window.png", self.result()["modes"][0]["issues"])
        frame.write_bytes(before)
        self.package_path.with_suffix(".partial").write_bytes(b"draft")
        self.engines[0].with_suffix(".partial").write_bytes(b"draft")
        report = self.result()
        self.assertIn("package.partial", report["issues"])
        self.assertIn("engine.partial", report["modes"][0]["issues"])


if __name__ == "__main__":
    unittest.main()
