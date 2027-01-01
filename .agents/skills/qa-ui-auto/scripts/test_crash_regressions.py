"""Keep the mandatory crash suite executable and require complete workflow evidence."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import yaml

from qa_ui_auto.ci import make_plan
from qa_ui_auto.feature_catalog import load_features
from qa_ui_auto.testcase import discover

ROOT = Path(__file__).resolve().parents[4]
PUBLIC_CRASHES = {"TC-BV2-PUBLIC-002", "TC-BV2-PUBLIC-003"}
EXPECTED = {
    *PUBLIC_CRASHES,
    "TC-BROWSER-008",
    "TC-NATIVE-CORE-001", "TC-TAOFFICE-203",
    "TC-IDE-C8-08-code-style-dialog-lifecycle-browser",
    "TC-WS-038", "TC-WS-039", "TC-WS-045", "TC-WS-051", "TC-WS-052",
    "TC-WS-053", "TC-WS-054", "TC-WS-055", "TC-WS-056", "TC-WS-057",
    "TC-MOBILE-012", "TC-MOBILE-013",
    "TC-FILE-OPEN-001", "TC-FILE-OPEN-002", "TC-FILE-OPEN-003",
    "TC-FILE-OPEN-004", "TC-FILE-OPEN-005", "TC-FILE-OPEN-006",
    "TC-FILE-OPEN-007", "TC-FILE-OPEN-008", "TC-FILE-OPEN-009", "TC-FILE-OPEN-010", "TC-FILE-OPEN-011", "TC-FILE-OPEN-012", "TC-FILE-OPEN-013",
    "TC-TAO-HOME-002",
    "TC-EXPLORER-013", "TC-EXPLORER-024", "TC-EXPLORER-026", "TC-FILE-OPEN-041", "TC-FILE-OPEN-049", "TC-MODULES-102",
    "TC-TAOFFICE-001", "TC-TAOFFICE-009", "TC-TAOFFICE-033", "TC-TAOFFICE-034",
    "TC-TAOFFICE-039", "TC-TAOFFICE-059", "TC-TAOFFICE-040", "TC-TAOFFICE-060", "TC-TAOFFICE-041", "TC-TAOFFICE-057", "TC-TAOFFICE-042", "TC-TAOFFICE-058",
    "TC-TAOFFICE-043", "TC-TAOFFICE-044", "TC-TAOFFICE-045", "TC-TAOFFICE-046",
    "TC-TAOFFICE-047", "TC-TAOFFICE-048",
    "TC-TAOFFICE-049", "TC-TAOFFICE-050", "TC-TAOFFICE-051", "TC-TAOFFICE-052", "TC-TAOFFICE-053", "TC-TAOFFICE-054",
    "TC-TAOFFICE-068", "TC-TAOFFICE-069", "TC-TAOFFICE-070", "TC-TAOFFICE-071",
    "TC-TAOFFICE-120", "TC-TAOFFICE-121", "TC-TAOFFICE-122", "TC-TAOFFICE-123",
}
BROWSER_ONLY = {
    "TC-WS-055", "TC-IDE-C8-08-code-style-dialog-lifecycle-browser", "TC-MOBILE-012",
    "TC-FILE-OPEN-001", "TC-FILE-OPEN-004", "TC-TAOFFICE-033", "TC-TAOFFICE-039", "TC-TAOFFICE-059",
    "TC-TAOFFICE-041", "TC-TAOFFICE-057", "TC-TAOFFICE-043", "TC-TAOFFICE-044", "TC-TAOFFICE-047",
    "TC-TAOFFICE-049", "TC-TAOFFICE-051", "TC-TAOFFICE-053",
    "TC-TAOFFICE-068", "TC-TAOFFICE-070",
    "TC-TAOFFICE-120", "TC-TAOFFICE-122",
}
NATIVE_ONLY = {
    *PUBLIC_CRASHES,
    "TC-NATIVE-CORE-001", "TC-TAOFFICE-203",
    "TC-WS-051", "TC-WS-054", "TC-WS-056", "TC-MOBILE-013", "TC-FILE-OPEN-002",
    "TC-FILE-OPEN-007", "TC-FILE-OPEN-009", "TC-FILE-OPEN-011", "TC-TAO-HOME-002",
    "TC-TAOFFICE-034", "TC-TAOFFICE-040", "TC-TAOFFICE-060", "TC-TAOFFICE-042", "TC-TAOFFICE-058", "TC-TAOFFICE-045", "TC-TAOFFICE-046",
    "TC-TAOFFICE-048",
    "TC-TAOFFICE-050", "TC-TAOFFICE-052", "TC-TAOFFICE-054",
    "TC-TAOFFICE-069", "TC-TAOFFICE-071",
    "TC-TAOFFICE-121", "TC-TAOFFICE-123",
    "TC-EXPLORER-026",
}
# Native OS-open cases declare Linux and Windows only; macOS native planning excludes them.
LINUX_WINDOWS_NATIVE_ONLY = {"TC-EXPLORER-024", "TC-EXPLORER-026"}


class LightweightPlanningImportsTest(unittest.TestCase):
    def test_native_registration_does_not_require_playwright(self):
        # Simulate the minimal hosted planner even on machines with Playwright installed.
        program = """
import importlib.abc
import sys

class WithoutPlaywright(importlib.abc.MetaPathFinder):
    def find_spec(self, fullname, path=None, target=None):
        if fullname == "playwright" or fullname.startswith("playwright."):
            raise ModuleNotFoundError("Playwright is unavailable to the planner", name=fullname)

sys.meta_path.insert(0, WithoutPlaywright())
from qa_ui_auto.native_steps import VERBS
from qa_ui_auto.fixtures import REGISTRY
from qa_ui_auto.mobile_desktop_remote import run

assert "mobile_service_probe" in VERBS
assert "mobile_browser_target" in REGISTRY
try:
    run(None, "", "")
except ModuleNotFoundError as error:
    assert error.name == "playwright", error
else:
    raise AssertionError("Real mobile browser execution must require Playwright")
"""
        result = subprocess.run(
            [sys.executable, "-B", "-c", program],
            cwd=ROOT,
            env={**os.environ, "PYTHONPATH": str(Path(__file__).resolve().parent)},
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


class CrashRegressionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = discover(ROOT / "qa-ui-auto-tests/cases")
        cls.features = load_features(ROOT / "qa-ui-auto-tests/feature-list.md")

    def test_tag_and_smoke_keep_every_reported_crash_and_boundary_case(self):
        cases = [c for c in self.cases if "crash-regression" in c.tags]
        self.assertEqual({c.id for c in cases}, EXPECTED)
        policy = yaml.safe_load((ROOT / "qa-ui-auto-tests/ci/policy.yaml").read_text())
        self.assertTrue(EXPECTED.issubset(policy["smoke"]))
        for case in cases:
            with self.subTest(case=case.id):
                self.assertIn("browser" if case.id in BROWSER_ONLY else "native", case.modes)
                self.assertTrue(any("assert_no_runtime_errors" in step for step in case.steps))
                self.assertIsNone(case.skip)

    @patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC="1")
    def test_full_tag_plans_all_three_packaged_release_webviews_and_browser_cases(self):
        args = argparse.Namespace(scope="selected", head="", base="", platforms="linux,windows,macos",
                                  modes="browser,native", case_ids="", features="", tags="crash-regression",
                                  shards="1", browser_workers=2)
        plan = make_plan(args, cases=self.cases, features=self.features)
        self.assertFalse(plan["gaps"])
        self.assertEqual(len(plan["entries"]), 6)
        for entry in plan["entries"]:
            expected = EXPECTED - (BROWSER_ONLY if entry["mode"] == "native" else NATIVE_ONLY)
            if entry["mode"] == "native" and entry["platform_key"] == "macos":
                expected -= LINUX_WINDOWS_NATIVE_ONLY
            self.assertEqual(set(entry["selected_ids"]), expected)
            self.assertEqual("release" in entry["capabilities"], entry["mode"] == "native")

    @patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC="1")
    def test_single_mode_tag_keeps_every_applicable_crash_without_scheduling_other_mode(self):
        for mode, excluded in (("browser", NATIVE_ONLY), ("native", BROWSER_ONLY)):
            with self.subTest(mode=mode):
                args = argparse.Namespace(scope="selected", head="", base="", platforms="linux,windows,macos",
                                          modes=mode, case_ids="", features="", tags="crash-regression",
                                          shards="1", browser_workers=2)
                plan = make_plan(args, cases=self.cases, features=self.features)
                self.assertFalse(plan["gaps"])
                self.assertEqual(len(plan["entries"]), 3)
                for entry in plan["entries"]:
                    self.assertEqual(entry["mode"], mode)
                    expected = EXPECTED - excluded
                    if entry["mode"] == "native" and entry["platform_key"] == "macos":
                        expected -= LINUX_WINDOWS_NATIVE_ONLY
                    self.assertEqual(set(entry["selected_ids"]), expected)
                self.assertEqual(bool(plan["builds"]), mode == "native")

    @patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC="")
    def test_unprovisioned_public_crashes_have_exact_gaps_and_strict_literal_ids(self):
        args = argparse.Namespace(scope="selected", head="", base="", platforms="linux,windows,macos",
                                  modes="native", case_ids="", features="", tags="crash-regression,ui-contract",
                                  shards="1", browser_workers=2)
        def plan():
            return make_plan(args, cases=self.cases, features=self.features)

        result = plan()
        self.assertCountEqual([(g["case"], g["platform"], g["mode"]) for g in result["gaps"]],
                              [(case, platform, "native") for case in PUBLIC_CRASHES
                               for platform in ("linux", "windows", "macos")])
        self.assertTrue(all("public HTTPS" in g["reason"] for g in result["gaps"]))
        for entry in result["entries"]:
            expected = EXPECTED - BROWSER_ONLY - PUBLIC_CRASHES
            if entry["platform_key"] == "macos":
                expected -= LINUX_WINDOWS_NATIVE_ONLY
            self.assertEqual(set(entry["selected_ids"]) & EXPECTED, expected)
        for case in PUBLIC_CRASHES:
            args.case_ids = case
            with self.assertRaisesRegex(ValueError, "explicit cases unavailable.*" + case):
                plan()
        args.case_ids = ""
        args.tags = "public-network,crash-regression"
        with self.assertRaisesRegex(ValueError, "explicit cases unavailable.*TC-BV2-PUBLIC-002"):
            plan()

    def test_literal_case_ids_still_fail_when_the_requested_mode_cannot_execute_them(self):
        for mode, case_id in (("browser", "TC-FILE-OPEN-007"), ("native", "TC-FILE-OPEN-004")):
            with self.subTest(mode=mode):
                args = argparse.Namespace(scope="selected", head="", base="", platforms="linux",
                                          modes=mode, case_ids=case_id, features="", tags="crash-regression",
                                          shards="1", browser_workers=2)
                with self.assertRaisesRegex(ValueError, "explicit cases unavailable"):
                    make_plan(args, cases=self.cases, features=self.features)

    def test_manual_and_scheduled_workflow_entries_keep_crash_suite(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-platforms.yml").read_text())
        plan = workflow["jobs"]["plan"]
        self.assertNotIn("if", plan, "Planning must not be skipped for manual or scheduled runs")
        env = next(s["env"] for s in plan["steps"] if s.get("name") == "Plan exact cases and dependencies")
        self.assertIn("github.event_name == 'schedule' && 'all'", env["QA_SCOPE"])
        self.assertNotIn("pull_request", env["QA_SCOPE"])
        self.assertNotIn("pull_request", env["QA_TAGS"])
        self.assertIn("inputs.scope == 'selected' || inputs.scope == 'impacted'", env["QA_TAGS"])
        self.assertIn("format('{0},crash-regression,ui-contract', inputs.tags)", env["QA_TAGS"])
        triggers = workflow.get("on", workflow.get(True))
        self.assertNotIn("pull_request", triggers)
        self.assertNotIn("push", triggers)
        self.assertIn("schedule", triggers)
        dispatch_inputs = triggers["workflow_dispatch"]["inputs"]
        self.assertNotIn("quick", dispatch_inputs)
        self.assertNotIn("QA_QUICK", env)
        self.assertNotIn("concurrency", workflow)
        self.assertEqual(dispatch_inputs["platforms"]["default"], "linux,windows,macos")
        self.assertEqual(dispatch_inputs["modes"]["default"], "browser,native")
        self.assertNotIn("inputs.quick", env["QA_TAGS"])
        self.assertEqual(workflow["jobs"]["summarize"]["name"], "qa-ui-auto-platforms-result")
        self.assertNotIn("!inputs.quick", workflow["jobs"]["publish-issues"]["if"])

    def test_completed_case_failures_do_not_fail_workflow_but_invalid_execution_does(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        gate = next(s for s in jobs["summarize"]["steps"] if s.get("name") == "Require complete QA execution evidence")
        self.assertEqual(gate["if"], "always() && needs.plan.result == 'success'")
        self.assertEqual(gate["run"], "python -m qa_ui_auto.ci_job_results verify")
        for summary, expected in (({"passed": True, "report_ok": True}, True),
                                  ({"passed": False, "report_ok": True}, True),
                                  ({"passed": False, "report_ok": False}, False),
                                  ({"passed": True, "report_ok": False}, False),
                                  ({"passed": True}, False), ({"report_ok": True}, False),
                                  ({"passed": False, "report_ok": "true"}, False), (None, False)):
            with self.subTest(summary=summary), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                directory = root / "qa-ui-auto-report"
                directory.mkdir()
                path = directory / "ci-summary.json"
                step_summary = root / "step-summary.md"
                if summary is not None:
                    path.write_text(json.dumps(summary))
                result = subprocess.run(
                    [sys.executable, "-B", "-m", "qa_ui_auto.ci_job_results", "verify"],
                    cwd=tmp, capture_output=True,
                    env={**os.environ, "PYTHONUTF8": "1", "GITHUB_STEP_SUMMARY": str(step_summary),
                         "PYTHONPATH": str(Path(__file__).resolve().parent)},
                )
                self.assertEqual(result.returncode == 0, expected, result.stderr)
                if summary is not None:
                    self.assertEqual(json.loads(path.read_text()), summary)
                    text = step_summary.read_text(encoding='utf-8')
                    self.assertEqual('Workflow execution: COMPLETE' in text, expected)
                    self.assertEqual('All planned cases passed: YES' in text, summary.get('passed') is True)
                    self.assertEqual(text, (directory / 'summary.md').read_text(encoding='utf-8'))


if __name__ == "__main__":
    unittest.main()
