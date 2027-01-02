"""Run the real Metal admission rules on deterministic control receipts."""
from __future__ import annotations

from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import campaign
import macos_metal as metal


class MacMetalTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.record = dict(platform="darwin-x86_64", source="a" * 40,
                           current=dict(sha256="b" * 64, pin="private-pin"))
        self.control = dict(binarySha256="c" * 64, model="Macmini8,1", registryId=123456789,
                            kind="intel", mac2=True, deviceCount=1, step="complete", exitCode=0,
                            redPixels=400000, whitePixels=400000, readbackPassed=True)

    def observe(self, platform="darwin-x86_64", **changes):
        def perform(folder, sdk, raw):
            self.assertEqual(sdk, {"darwin-x86_64": "macosx64", "darwin-aarch64": "macosarm64"}[platform])
            self.assertFalse(list(folder.iterdir()))
            raw["metal"] = dict(self.control, **changes)
            return metal.mac_graphics.assess(raw["metal"])

        with tempfile.TemporaryDirectory(dir=self.base) as folder, \
                patch.object(metal, "current", return_value=platform), \
                patch.object(metal.mac_graphics, "preflight", side_effect=perform):
            output = Path(folder)
            valid = metal.capture(self.base, output, dict(self.record, platform=platform))
            text = (output / "macos-metal.json").read_text()
            proof = json.loads(text)
            self.assertEqual(valid, proof["status"] != "invalid")
            self.assertEqual(proof["source"], self.record["source"])
            self.assertEqual(proof["packageSha256"], self.record["current"]["sha256"])
            self.assertEqual(proof["platform"], platform)
            for private in ("Macmini", "VirtualMac", "123456789", "registryId", "private-pin", "kind"):
                self.assertNotIn(private, text)
            return proof

    def test_rendered_frames_do_not_prove_angle_or_a_cef_launch(self):
        refused = self.observe(model="Macmini6,2", mac2=False)
        self.assertEqual(refused["status"], "unavailable")
        self.assertEqual(refused["reasons"], ["angle-model", "angle-mac2"])
        self.assertTrue(refused["queueReadback"])
        self.assertEqual((refused["redPixels"], refused["whitePixels"]), (400000, 400000))
        for platform, model in (("darwin-x86_64", "Macmini8,1"), ("darwin-aarch64", "VirtualMac2,1")):
            eligible = self.observe(platform, model=model)
            self.assertEqual(eligible["status"], "eligible")
            self.assertEqual(eligible["reasons"], [])
            self.assertNotIn("passed", eligible)
            self.assertNotIn("cefLaunched", eligible)

    def test_only_the_exact_missing_device_control_can_lack_both_frames(self):
        missing = dict(exitCode=1, step="no-metal-device", mac2=False, deviceCount=0, registryId=0,
                       readbackPassed=False, redPixels=0, whitePixels=0)
        self.assertEqual(self.observe(**missing)["reasons"], ["no-metal-device"])
        for changes in (dict(missing, registryId=1), dict(missing, exitCode=0),
                        dict(missing, deviceCount=False), dict(whitePixels=0, mac2=False),
                        dict(mac2=None), dict(model=""), dict(binarySha256="private-pin")):
            with self.subTest(changes=changes):
                self.assertEqual(self.observe(**changes)["status"], "invalid")

    def test_other_platforms_or_substituted_receipts_do_not_run_the_probe(self):
        for current in ("darwin-aarch64", "linux-x86_64", "windows-x86_64"):
            with patch.object(metal, "current", return_value=current), \
                    patch.object(metal.mac_graphics, "preflight") as probe, self.assertRaises(ValueError):
                metal.capture(self.base, self.base, self.record)
            probe.assert_not_called()

    def test_a_failed_probe_does_not_skip_the_signed_campaign_or_leak_command_arguments(self):
        output = self.base / "output"
        argv = ["campaign", "relay", "--output", str(output), "--cache", str(self.base / "cache"),
                "--target", str(self.base / "target")]
        with ExitStack() as stack:
            for module, key, value in (
                    (campaign, "current", "darwin-x86_64"), (metal, "current", "darwin-x86_64"),
                    (campaign, "clean_source", self.record["source"]), (campaign, "record_stage", None),
                    (campaign, "assemble", {"upgrade": False}), (campaign, "qualify", None),
                    (campaign, "pinned_env", self.record), (campaign, "run", 0)):
                stack.enter_context(patch.object(module, key, return_value=value))
            stack.enter_context(patch.dict(os.environ, {"GITHUB_ACTIONS": "true",
                                                       "RUNNER_ENVIRONMENT": "github-hosted"}, clear=True))
            stack.enter_context(patch.object(sys, "platform", "darwin"))
            stack.enter_context(patch.object(sys, "argv", argv))
            stack.enter_context(patch.object(metal.mac_graphics, "preflight",
                                             side_effect=subprocess.TimeoutExpired("private-path", 1)))
            desktop = stack.enter_context(patch.object(campaign, "hosted"))
            with self.assertRaisesRegex(ValueError, "Incomplete macOS Metal control"):
                campaign.main()
            self.assertEqual(desktop.call_args.args[:2], ("relay", ("TC-BV2-COMPAT-019",)))
        text = (output / "macos-metal.json").read_text()
        self.assertNotIn("private-path", text)
        self.assertEqual(json.loads(text)["reasons"], ["timeout"])
