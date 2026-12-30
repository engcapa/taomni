"""Closed activation paths for the Linux QA CEF receipt bridge."""
from __future__ import annotations

import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto import browser_cef_observation as probe
from qa_ui_auto.fixtures import browser_cef_linux as fixture
from qa_ui_auto.steps import StepError


class LinuxPrototype(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.directory = Path(work.name).resolve() / "TC-BV2-011"
        self.directory.mkdir()
        self.owner = SimpleNamespace(case_id=self.directory.name, case_dir=self.directory,
                                     report_root=self.directory.parent,
                                     cfg={"app": {"mode": "native"}}, fixtures=fixture.FIXTURES)
        self.context = SimpleNamespace(fixture_context=self.owner, session=object(),
                                       case_dir=self.directory, cfg=self.owner.cfg)
        for mocked in (patch.object(fixture.platform, "system", return_value="Linux"),
                       patch.object(fixture.platform, "machine", return_value="x86_64"),
                       patch.dict("os.environ", {fixture.ENV: "matrix=cef-run@" + "e" * 64})):
            mocked.start()
            self.addCleanup(mocked.stop)

    def prepare(self):
        def bind(owner, scope):
            scope.binary_digest = "1" * 64
            return {"proof": "fixture"}

        with patch.object(fixture, "candidate", side_effect=bind), \
                patch.object(fixture, "retired_commands", return_value=("retired",)):
            fixture.setup(self.owner)

    def test_unrelated_case_modes_and_injected_selectors_never_reach_a_native_observer(self):
        with patch.object(probe, "review") as invoked:
            with self.assertRaises(StepError):
                probe.run(self.context, "startup")
            with patch.dict("os.environ", {fixture.ENV: "/outside/receipt.json"}):
                with self.assertRaises(StepError):
                    fixture.setup(self.owner)
            self.owner.cfg["app"]["mode"] = "browser"
            with self.assertRaises(StepError):
                fixture.setup(self.owner)
            self.owner.cfg["app"]["mode"] = "native"
            self.owner.case_id = "TC-BV2-009"
            with self.assertRaises(StepError):
                fixture.setup(self.owner)
            invoked.assert_not_called()

    def test_fixed_case_requires_a_new_process_and_the_same_pins(self):
        self.prepare()
        with patch.object(probe, "retained_marker", return_value="held"), \
                patch.object(probe, "observe_linux_core", return_value={"pid": 100, "created": 40}), \
                patch.object(probe, "review") as invoked:
            with self.assertRaises(StepError):
                probe.run(self.context, "engine")
            probe.run(self.context, "startup")
            with self.assertRaises(StepError):
                probe.run(self.context, "startup")
            with patch.dict("os.environ", {fixture.ENV: "matrix=cef-new@" + "f" * 64}):
                with self.assertRaises(StepError):
                    probe.run(self.context, "restart")
            with self.assertRaisesRegex(StepError, "not restarted"):
                probe.run(self.context, "restart")
            invoked.assert_not_called()

    def test_blocked_launch_keeps_both_core_observations_and_cannot_claim_a_pass(self):
        self.prepare()
        live = [{"pid": 11, "created": birth} for birth in (92, 93, 93)]
        with patch.object(probe, "retained_marker", return_value="held"), \
                patch.object(probe, "observe_linux_core", side_effect=live), \
                patch.object(probe, "source_identity", return_value="2" * 64), \
                patch.object(probe, "review", return_value={
                    "passed": False, "failedDisruptions": 1, "offlineMappings": [],
                    "desktop": {"binarySha256": "1" * 64, "sourceSha256": "2" * 64,
                                "fixtureReleased": False, "guardsComplete": True}}):
            probe.run(self.context, "startup")
            probe.run(self.context, "restart")
            with self.assertRaises(StepError):
                probe.run(self.context, "package")
            with self.assertRaisesRegex(StepError, "remains blocked"):
                probe.run(self.context, "engine")
        for name in ("startup", "restart", "engine"):
            record = json.loads((self.directory / f"cef-{name}.json").read_bytes())
            self.assertIs(record["passed"], name != "engine")
        self.assertEqual(record["prototype"]["failedDisruptions"], 1)
        self.assertEqual(record["prototype"]["offlineMappings"], [])
        self.assertIs(record["prototype"]["desktop"]["guardsComplete"], True)

    def test_sdk_scope_cannot_use_the_ordinary_pins_or_claim_an_engine_result(self):
        dest = self.directory.parent / fixture.SDK_CASE
        dest.mkdir()
        self.owner.case_id = fixture.SDK_CASE
        self.owner.case_dir = self.context.case_dir = dest
        with self.assertRaises(StepError):
            self.prepare()
        self.owner.fixtures = fixture.SDK_FIXTURES
        pins = "cpu=cef-sdk@" + "a" * 64 + ",upgrade=cef-upgrade@" + "b" * 64
        result = {"binarySha256": "1" * 64, "sourceSha256": "2" * 64, "lifecycleVerified": True}
        live = [{"pid": 81, "created": birth} for birth in (21, 22, 22, 22)]
        with patch.dict("os.environ", {fixture.SDK_ENV: pins}), \
                patch.object(probe, "retained_marker", return_value="held"), \
                patch.object(probe, "observe_linux_core", side_effect=live), \
                patch.object(probe, "source_identity", return_value="2" * 64), \
                patch.object(probe, "review") as review:
            self.prepare()
            probe.run(self.context, "startup")
            probe.run(self.context, "restart")
            with self.assertRaises(StepError):
                probe.run(self.context, "engine")
            review.return_value = dict(result, binarySha256="3" * 64)
            with self.assertRaisesRegex(StepError, "current Linux desktop"):
                probe.run(self.context, "sdk")
            record = dest / "cef-sdk.json"
            self.assertFalse(json.loads(record.read_bytes())["passed"])
            record.unlink()
            review.return_value = result
            probe.run(self.context, "sdk")
            review.assert_called_with(fixture.SDK_CASE, pins)
            self.assertTrue(json.loads(record.read_bytes())["passed"])
            self.assertNotIn("passed", json.loads(record.read_bytes())["prototype"])

    def test_independent_desktop_must_match_the_verified_application(self):
        self.prepare()
        proof = {"binarySha256": "1" * 64, "sourceSha256": "2" * 64,
                 "fixtureReleased": False, "guardsComplete": True}
        live = [{"pid": 11, "created": birth} for birth in (92, 93, 93, 93, 93, 93, 93)]
        with patch.object(probe, "retained_marker", return_value="held"), \
                patch.object(probe, "observe_linux_core", side_effect=live), \
                patch.object(probe, "source_identity", return_value="2" * 64), \
                patch.object(probe, "review") as review:
            probe.run(self.context, "startup")
            probe.run(self.context, "restart")
            for changed in ({"binarySha256": "3" * 64}, {"sourceSha256": "4" * 64},
                            {"fixtureReleased": True}, {"guardsComplete": False}):
                review.return_value = {"passed": True, "desktop": {**proof, **changed}}
                with self.subTest(changed=changed), self.assertRaisesRegex(StepError, "desktop"):
                    probe.run(self.context, "engine")
                file = self.directory / "cef-engine.json"
                self.assertFalse(json.loads(file.read_bytes())["passed"])
                file.unlink()
            review.return_value = {"passed": True, "desktop": proof}
            probe.run(self.context, "engine")
            review.assert_called_with("TC-BV2-011", fixture.configured())
