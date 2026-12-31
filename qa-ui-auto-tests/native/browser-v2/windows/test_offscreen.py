"""Offline protocol and buffer tests only. Do not start a Job or a CEF process."""
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import MagicMock, call, patch

from PIL import Image

from candidate import COMPARISON, VERSION, WINDOWS_SDK, bootstrap, distribution, notices
from lifecycle_trace import review_success
from offscreen_frames import FRAMES, pixels, replay
from probe_modes import (
    AC12_OSR, AC12_WORKBENCH, AC_OSR, AC_WORKBENCH, ISOLATED_WINDOW, OSR, WORKBENCH, validate_modes,
)
import review_offscreen
from startup_policy import NETWORK, observe_comparison, reviewed_switches
import test_review_lifecycle as archive
from test_review_lifecycle import observation
from test_network_stability import access_sample

if sys.platform == "win32":
    from engine import exercise


def bitmap(name):
    image = Image.new("RGBA", (800, 500), FRAMES[name])
    if name != "blank":
        image.paste((255, 255, 255), (48, 160, 248, 216))
        image.paste((93, 225, 191), (264, 160, 464, 216))
    return image.tobytes("raw", "BGRA")


def fixture(version=VERSION):
    record = observation("install-window", {}, 0)
    del record["window"]
    record.update(cef=version, mode=OSR, startupDirectoryIntact=True, input=record["fixture"])
    record["fixture"][2].update(angle="d3d11", graphicsModules=["d3d11.dll", "dxgi.dll"])
    record["fixture"][3]["isolatedStartup"] = True
    events = [bootstrap(version), "launch gpu", "launch network", "profile-ready",
              "offscreen", "launch renderer", "frame blank", "blank", "heartbeat-sent", "heartbeat",
              "released", "frame page", "loaded", "script-ready", "input-sent",
              "input-ready", "frame input", "closed", "shutdown", "normal-exit"]
    record["events"] = [{"event": name, "ms": i} for i, name in enumerate(events)]
    record["heartbeatMs"] = [1.1]
    return record


class OffscreenChecks(unittest.TestCase):
    def test_unsigned_network_control_cannot_be_relabelled_as_signed_osr(self):
        for field in [{"purpose": "sdk-blank-only"}, {"releaseEligible": False}, {"originalImages": {}}]:
            with self.subTest(field=field):
                self.assertIn("sdkControl", review_success({**fixture(), **field}))
        record = fixture()
        record["fixture"][3].update(lpac=False, packageAccess={
            "allApplications": True, "restrictedApplications": True, "lpac": False,
        })
        self.assertIn("processes", review_success(record))

    def test_standard_candidate_binds_live_and_historical_tokens_without_lpac_credit(self):
        record = fixture()
        record.update(mode=AC_OSR)
        self.assertIn("processes", review_success(record))
        for members in [record["jobTimeline"]["processes"], *(record[k] for k in ("blank", "release", "fixture", "input"))]:
            members[3].update(lpac=False, directoryAccess=access_sample(), packageAccess={
                "allApplications": True, "restrictedApplications": True, "lpac": False,
            })
        record["events"].insert(13, {"event": "denied metrics", "ms": 12.5})
        self.assertIn("processes", review_success(record))
        record["jobTimeline"]["processes"][2]["gpuDirectoryCharacters"] = 92
        self.assertEqual(review_success(record), [])
        for phase in ("blank", "release", "fixture", "input"):
            for key, sample in access_sample().items():
                for field, value in sample.items():
                    with self.subTest(phase=phase, key=key, field=field):
                        broken = deepcopy(record)
                        broken[phase][3]["directoryAccess"][key][field] = not value
                        self.assertIn("processes", review_success(broken))
        layered = deepcopy(record)
        layered.update(mode=AC12_OSR)
        self.assertIn("processes", review_success(layered))
        for phase in ("blank", "release", "fixture", "input"):
            layered[phase][2].update(angle="d3d11on12", graphicsModules=[
                "d3d11.dll", "dxgi.dll", "d3d11on12.dll", "d3d12.dll",
            ])
        self.assertEqual(review_success(layered), [])
        self.assertIn("processes", review_success({**layered, "mode": AC_OSR}))
        for changes in ({"mode": OSR}, {"cef": COMPARISON}, {"purpose": "sdk-blank-only"}):
            self.assertTrue(review_success({**record, **changes}))
        for bad in ({"lpac": True}, {"integrityRid": 8192}, {"installCapability": False},
                    {"packageAccess": {}}, {"sandbox": "none"}):
            broken = deepcopy(record)
            broken["input"][3].update(bad)
            self.assertIn("processes", review_success(broken))
        record["events"].insert(13, {"event": "denied metrics", "ms": 12.5})
        self.assertTrue(review_success(record))

    def test_native_reviewer_requires_matching_receipts_and_raw_pixels(self):
        sample = archive.LifecycleTests()
        sample.setUp()
        self.addCleanup(sample.doCleanups)
        folder = sample.path / "00-install-osr"
        folder.mkdir()
        run = archive.save(sample.run_path, {**sample.run, "modes": [OSR], "cef": VERSION})
        package = archive.save(sample.package_path, sample.package)
        record = {**fixture(), **sample.pins, "offscreenFrames": {}}
        for name in FRAMES:
            data = bitmap(name)
            record["offscreenFrames"][name] = sha256(data).hexdigest()
            (folder / (name + ".bgra")).write_bytes(data)
        engine = archive.save(folder / "engine.json", record)
        pins = ",".join(["aabbccdd11223344", "1234567890abcdef", sample.build,
                         sample.controller, run, package, engine])
        with patch.object(review_offscreen, "WORK", sample.path.parent.parent), \
                patch.object(review_offscreen, "compare_sources"), \
                patch.object(review_offscreen.subprocess, "check_output", return_value=sample.run["commit"]):
            self.assertEqual(review_offscreen.verify(pins)["scope"], "offline-osr")
            with self.assertRaisesRegex(ValueError, "wrong OSR receipt"):
                review_offscreen.verify(pins.replace(engine, "0" * 64))
            (folder / "input.bgra").write_bytes(bitmap("page"))
            with self.assertRaisesRegex(ValueError, "incomplete OSR"):
                review_offscreen.verify(pins)

    def test_sdk_pins_and_controller_scopes_do_not_mix(self):
        self.assertNotEqual(notices(VERSION), notices(COMPARISON))
        for version, pin in WINDOWS_SDK.items():
            self.assertEqual(distribution({"cef": version, "distributionSha256": pin.digest}), version)
            for other in WINDOWS_SDK:
                if other != version:
                    with self.assertRaises(ValueError):
                        distribution({"cef": other, "distributionSha256": pin.digest})
        for mode in (ISOLATED_WINDOW, OSR, WORKBENCH, AC_OSR, AC_WORKBENCH, AC12_OSR, AC12_WORKBENCH):
            validate_modes([mode])
            for extra in ("install-window", mode, "window", "host-deny"):
                with self.assertRaises(ValueError):
                    validate_modes([mode, extra])

    def test_workbench_requires_separate_authority_and_bounded_delivery(self):
        record = fixture()
        record.update(mode=WORKBENCH, workbenchExit=deepcopy(record["input"]),
                      workbench={"frames": 3, "acks": 2, "bytes": 4800000, "peakTabs": 2,
                                 "tabsOpened": 2, "privateTabs": 1, "commands": 8, "ackMs": [12, 18]})
        record["events"][-3:-3] = [{"event": name, "ms": 16.5} for name in
                                   ("interactive", "launch renderer", "workbench-close")]
        self.assertEqual(review_success(record), [])
        for key in ("workbench", "workbenchExit", "input", "fixture"):
            broken = deepcopy(record)
            del broken[key]
            self.assertTrue(review_success(broken))
        for change in ({"acks": 0}, {"bytes": 0}, {"peakTabs": 9}, {"privateTabs": 3}, {"ackMs": [12]}):
            broken = deepcopy(record)
            broken["workbench"].update(change)
            self.assertIn("protocol", review_success(broken))
        record["mode"] = OSR
        self.assertIn("protocol", review_success(record))

    def test_windows_switch_aliases_are_checked_before_classification(self):
        for value in ("-NO-SANDBOX", "/disable-gpu-sandbox", "--Single-Process", "--enable-unsafe-swiftshader",
                      "--remote-debugging-port=1", "/type=renderer", "--service-sandbox-type=none"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                reviewed_switches(["--type=gpu-process", value])

    def test_network_and_gpu_observations_only_keep_closed_labels(self):
        process = MagicMock()
        cwd = Path("private")
        network = {"service": NETWORK, "role": "utility"}
        gpu = {"role": "gpu-process"}
        expected = "--user-data-dir=" + str(cwd / "network-startup")
        observe_comparison(process, [expected], network, cwd, OSR)
        self.assertEqual(network, {"service": NETWORK, "role": "utility", "isolatedStartup": True})
        for args in ([], ["--user-data-dir=private"], [expected, "--user-data-dir=other"]):
            with self.assertRaises(ValueError):
                observe_comparison(process, args, network, cwd, OSR)
        flags = ["--use-gl=angle", "--use-angle=d3d11"]
        for image in (None, "d3d10warp.dll", "vk_swiftshader.dll"):
            names = ["d3d11.dll", "dxgi.dll"] + ([image] if image else [])
            process.memory_maps.return_value = [MagicMock(path=str(cwd / name)) for name in names]
            if image:
                with self.assertRaises(ValueError):
                    observe_comparison(process, flags, gpu, cwd, OSR)
            else:
                observe_comparison(process, flags, gpu, cwd, OSR)
                self.assertNotIn("private", str(gpu))
        for args in ([], flags[:1], flags + ["--disable-gpu"], flags + ["--use-angle=swiftshader"]):
            with self.assertRaises(ValueError):
                observe_comparison(process, args, gpu, cwd, OSR)

    def test_layered_d3d_needs_both_libraries_and_rejects_warp_and_direct_mode(self):
        process = MagicMock()
        flags = ["--use-gl=angle", "--use-angle=d3d11on12"]
        modules = ["d3d11.dll", "dxgi.dll", "d3d11on12.dll", "d3d12.dll"]

        def observe(names, mode):
            process.memory_maps.return_value = [MagicMock(path=name) for name in names]
            member = {"role": "gpu-process"}
            observe_comparison(process, flags, member, Path("private"), mode)
            return member

        for mode in (AC12_OSR, AC12_WORKBENCH):
            self.assertEqual(observe(modules, mode)["graphicsModules"], modules)
            for missing in modules:
                with self.subTest(missing=missing), self.assertRaises(ValueError):
                    observe([name for name in modules if name != missing], mode)
            for extra in ("d3d10warp.dll", "d3d12warp.dll", "vk_swiftshader.dll"):
                with self.subTest(extra=extra), self.assertRaises(ValueError):
                    observe([*modules, extra], mode)
        for direct in (OSR, WORKBENCH, AC_OSR, AC_WORKBENCH):
            with self.subTest(direct=direct), self.assertRaises(ValueError):
                observe(modules, direct)

    def test_replay_checks_real_pixels_even_with_a_matching_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            frames = {}
            for name in FRAMES:
                buf = bitmap(name)
                frames[name] = sha256(buf).hexdigest()
                (root / (name + ".bgra")).write_bytes(buf)
                with self.assertRaises(ValueError):
                    pixels(buf[:-1], name)
                with self.assertRaises(ValueError):
                    pixels(buf[:-1] + b"\x00", name)
            replay(root, {"offscreenFrames": frames}, {"sha256": {}})
            frames["input"] = frames["page"]
            (root / "input.bgra").write_bytes(bitmap("page"))
            with self.assertRaises(ValueError):
                replay(root, {"offscreenFrames": frames}, {"sha256": {}})

    def test_evidence_requires_all_censuses_and_both_input_signals(self):
        for version in WINDOWS_SDK:
            self.assertEqual(review_success(fixture(version)), [])
        for name in ("frame blank", "loaded", "frame page", "input-sent", "input-ready", "frame input"):
            record = fixture()
            record["events"] = [item for item in record["events"] if item["event"] != name]
            self.assertIn("protocol", review_success(record))
        for key in ("blank", "release", "fixture", "input"):
            for index, field in ((2, "graphicsModules"), (3, "isolatedStartup"), (3, "installCapability")):
                record = fixture()
                record[key] = deepcopy(record[key])
                del record[key][index][field]
                self.assertIn("processes", review_success(record))
        for row in (2, 3):
            record = fixture()
            history = record["jobTimeline"]["processes"]
            history.append({**history[row], "pid": 502})
            self.assertIn("processes", review_success(record))

    @unittest.skipUnless(sys.platform == "win32", "Windows supervisor")
    def test_live_protocol_orders_commands_and_refuses_early_or_retired_results(self):
        for case in ("complete", "other-sdk", "early-input", "gpu-restart", "network-restart", "wrong-pixels"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                record = fixture(COMPARISON)
                record["events"] = []
                record["heartbeatMs"] = []
                for row in record["jobTimeline"]["processes"]:
                    del row["exitCode"]
                root = Path(tmp).resolve()
                output = root / "output"
                output.mkdir()
                for name in FRAMES:
                    buf = bitmap("page" if name == "input" and case == "wrong-pixels" else name)
                    (root / (name + ".bgra")).write_bytes(buf)
                job, pipe = MagicMock(pid=101), MagicMock()
                job.exit_status.side_effect = [None, None, None, None, 0]
                start = [bootstrap(VERSION if case == "other-sdk" else COMPARISON),
                         "launch gpu", "launch network", "profile-ready", "offscreen",
                         "launch renderer", "blank", "frame blank"]
                if case == "early-input":
                    start.append("input-ready")
                reply = ["heartbeat"]
                if case.endswith("-restart"):
                    reply.append("launch " + case.split("-")[0])
                pipe.receive.side_effect = [start, reply, ["loaded", "script-ready", "frame page"],
                                            ["frame input", "input-ready"], ["closed"], ["shutdown"]]
                with patch("engine.loaded_libraries", return_value=record["mapped"]), \
                        patch("engine.check_directory"), patch("engine.observe_members", return_value=record["blank"]):
                    def run():
                        exercise(job, pipe, root, output, OSR, record, time.monotonic(), root)
                    if case == "complete":
                        run()
                        self.assertEqual(pipe.command.mock_calls, [call(c) for c in (b"H", b"F", b"I", b"Q")])
                        replay(output, record, {"sha256": {}})
                        self.assertNotIn("window", json.dumps(record))
                    else:
                        with self.assertRaises(ValueError):
                            run()
                        forbidden = b"Q" if case == "wrong-pixels" else b"F"
                        self.assertNotIn(call(forbidden), pipe.command.mock_calls)
