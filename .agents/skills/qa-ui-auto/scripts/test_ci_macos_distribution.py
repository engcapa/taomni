"""Warm full ARM64 runs use all eight original shards on three unprivileged runners."""
from contextlib import chdir
from copy import deepcopy
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from ci_live_shards import blocked_entries
from qa_ui_auto import ci_job_results, ci_macos_browser, ci_macos_exports
from qa_ui_auto.ci_macos_browser import host_sequences, verify_pair
from qa_ui_auto.ci_sharding import MATRIX_FIELDS
from qa_ui_auto.linux_profiles import LINUX_PROFILES
import test_ci_macos_allocations as allocations
from test_ci_macos_allocations import args, example
from test_ci_macos_sequence import HEAD, KEY, action, run_planner, workflow, write_plan


def full():
    return dict(example(), linux_profiles=list(LINUX_PROFILES))


def expand(machine):
    """Follow the two composite actions without using the production label logic."""
    if machine.get("browsers_first"):
        yield machine["followup"]
        if "followup" in machine["followup"]:
            yield machine["followup"]["followup"]
    yield machine
    if "next_pair" in machine:
        yield machine["next_pair"]
        yield machine["next_pair"]["followup"]


def original(row):
    return {field: row[field] for field in MATRIX_FIELDS}


def three_jobs(plan):
    fixtures = allocations.GateTests()
    jobs = fixtures.jobs(example())
    planned = run_planner(plan, recipes="rdp")
    for key in ("macos_host_matrix", "macos_early"):
        jobs["plan"]["outputs"][key] = json.dumps({"include": planned[key]})
    return jobs


class DistributionTests(unittest.TestCase):
    def test_three_allocations_match_all_original_rows_and_leave_package_producers_intact(self):
        plan = full()
        reference = deepcopy(plan)
        baseline = run_planner(example(), recipes="rdp")
        current = run_planner(plan, recipes="rdp")
        a, b, c = host_sequences(plan, HEAD)
        self.assertEqual(plan, reference)
        self.assertEqual(current["macos_host_matrix"], [a])
        self.assertEqual(current["macos_early"], [b, c])
        for name in ("macos_shared", "macos_independent", "macos_extra"):
            self.assertEqual(current[name], baseline[name])
        self.assertEqual([len(list(expand(p))) for p in (a, b, c)], [3, 2, 3])
        self.assertCountEqual([original(r) for p in (a, b, c) for r in expand(p)],
                              [original(r) for r in plan["entries"]])
        self.assertNotIn("followup", a)
        self.assertNotIn("next_pair", b)
        self.assertNotIn("next_pair", c)
        self.assertEqual(a["next_pair"], baseline["macos_host_matrix"][0]["next_pair"])
        self.assertEqual(b["followup"], baseline["macos_early"][0]["followup"])
        self.assertEqual(original(c["followup"]), baseline["macos_host_matrix"][0]["followup"])
        self.assertEqual(c["followup"]["followup"], baseline["macos_early"][0]["next_pair"]["followup"])
        self.assertIn("first-upgrade-installer", c["capabilities"])
        self.assertIn("legacy-installer", a["next_pair"]["capabilities"])
        self.assertEqual(list(expand(a))[-1]["workers"], 1)

    def test_the_existing_dual_admission_remains_mandatory(self):
        plan = full()
        for kwargs in (dict(recipes="plain"), dict(recipes=""), dict(recipes="rdp", release="99"),
                       dict(recipes="rdp", pinned=False)):
            schedule = run_planner(plan, **kwargs)
            self.assertTrue(schedule["macos_extra"])
            self.assertNotIn("allocation_label", str(schedule))
        self.assertEqual(len(host_sequences(example(), HEAD)), 2)
        self.assertIsNone(host_sequences(self.on_image("macos-15-intel"), HEAD))
        plan["entries"][4]["estimated_seconds"] = 8500
        self.assertIsNone(host_sequences(plan, HEAD))

    @staticmethod
    def on_image(image):
        plan = full()
        plan["macos_runner"] = image
        for row in plan["entries"] + plan["builds"]:
            row["runner"] = image
        return plan

    def test_alternate_arm64_image_keeps_all_receipts_and_requires_its_own_warm_recipe(self):
        plan = self.on_image("macos-15")
        for recipes in ("", "plain"):
            self.assertTrue(run_planner(plan, recipes=recipes)["macos_extra"])
        warm = run_planner(plan, recipes="rdp")
        machines = warm["macos_host_matrix"] + warm["macos_early"]
        self.assertEqual(len(machines), 3)
        self.assertFalse(warm["macos_extra"])
        self.assertCountEqual([original(r) for p in machines for r in expand(p)],
                              [original(r) for r in plan["entries"]])
        gates = allocations.GateTests()
        jobs = three_jobs(plan)
        gates.verify(plan, jobs, success=True)
        gates.verify(plan, jobs, missing=machines[-1]["id"])
        jobs["packages-macos-shared"]["outputs"].pop("apple_signed")
        gates.verify(plan, jobs)
        for row in plan["entries"] + plan["builds"]:
            with patch.dict(row, runner="macos-26"):
                self.assertIsNone(host_sequences(plan, HEAD))

    def test_owners_and_producer_must_match_each_expanded_allocation(self):
        plan = full()
        machines = host_sequences(plan, HEAD)
        by_id = {row["id"]: row for row in plan["entries"]}
        for index, machine in enumerate(machines):
            verify_pair(plan, machine, HEAD, "23", "1")
            labels = [row["id"] for row in expand(machine)]
            self.assertEqual(machine["allocation_label"], " + ".join(labels))
            lane = "execute-macos-native" if index else "macos-hosts"
            job = dict(name=lane+" / "+machine["allocation_label"], status="in_progress")
            self.assertFalse(blocked_entries(by_id, [job]))
            job["status"] = "completed"
            self.assertEqual(blocked_entries(by_id, [job]), set(labels))
            for wrong in (dict(machine, allocation_label="changed"), dict(machine, workers=2)):
                with self.assertRaises(ValueError):
                    verify_pair(plan, wrong, HEAD, "23", "1")
            if index:
                with self.assertRaises(ValueError):
                    ci_macos_exports.verify_selection(plan, **args(plan, machine))
        label, hosts, _ = ci_macos_exports.verify_selection(plan, **args(plan, machines[0]))
        self.assertEqual(label, "macos-hosts / "+machines[0]["allocation_label"])
        self.assertEqual(len(hosts), 15)

    def test_both_peer_previews_are_verified_before_starting_any_service(self):
        plan = full()
        a, b, c = host_sequences(plan, HEAD)
        extra = c["followup"]
        verify_pair(plan, extra, HEAD, "23", "1")
        for key, value in (("workers", 1), ("capabilities", ["vnc"]), ("id", "unknown")):
            bad = deepcopy(c)
            bad["followup"]["followup"][key] = value
            for pair in (bad, bad["followup"]):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    verify_pair(plan, pair, HEAD, "23", "1")
        with self.assertRaises(ValueError):
            verify_pair(plan, extra, HEAD, "23", "2")
        env = dict(GITHUB_SHA=HEAD, GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_WORKFLOW_SHA=HEAD,
                   QA_FIRST_RELEASE_RUN="", QA_ARTIFACT_KEY=KEY, RUNNER_OS="macOS", RUNNER_ARCH="ARM64")
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env):
            write_plan(plan)
            for row in (b, c):
                with patch.dict(os.environ, QA_BROWSER_PAIR=json.dumps(row)), patch.object(
                        sys, "argv", ["browser", "verify-first"]):
                    ci_macos_browser.main()
                with self.assertRaises(ValueError):
                    ci_macos_browser.verify_next(row, env, Path(tmp))
            with patch.dict(os.environ, GITHUB_ENV="out", QA_BROWSER_PAIR=json.dumps(a)), patch.object(
                    sys, "argv", ["browser", "verify-next"]):
                ci_macos_browser.main()
                self.assertEqual(len(Path("out").read_text().splitlines()), 22)
            with patch.object(sys, "argv", ["browser"]), patch.dict(
                    os.environ, QA_BROWSER_PAIR=json.dumps(extra), GITHUB_REPOSITORY="engcapa/taomni"), patch.object(
                    ci_macos_browser, "wait_previews") as observe:
                ci_macos_browser.main()
                self.assertEqual(observe.call_args.args[1:], (plan, extra["followup"], KEY))

    def test_aggregate_requires_all_eight_receipts_and_both_exact_matrix_rows(self):
        plan = full()
        jobs = three_jobs(plan)
        gates = allocations.GateTests()
        gates.verify(plan, jobs, success=True)
        with patch.dict(os.environ, GITHUB_SHA=HEAD):
            rows = ci_job_results.distributed_shards(plan, jobs["plan"]["outputs"])
        self.assertEqual(len(rows["macos-hosts"]), 3)
        self.assertEqual(len(rows["execute-macos-native"]), 5)
        for row in plan["entries"]:
            gates.verify(plan, jobs, missing=row["id"])
        gates.verify(plan, gates.jobs(example()))
        for field in ("macos_host_matrix", "macos_early"):
            broken = deepcopy(jobs)
            outputs = broken["plan"]["outputs"]
            matrix = json.loads(outputs[field])
            matrix["include"][-1].pop("allocation_label")
            outputs[field] = json.dumps(matrix)
            gates.verify(plan, broken)
        for index in (0, 1):
            broken = deepcopy(jobs)
            outputs = broken["plan"]["outputs"]
            matrix = json.loads(outputs["macos_early"])
            matrix["include"].pop(index)
            outputs["macos_early"] = json.dumps(matrix)
            gates.verify(plan, broken)

    def test_preview_conditions_and_consumer_limit_cover_both_machines(self):
        entry = workflow("entry")["entry"]
        self.assertIn("matrix.allocation_label ||", entry["name"])
        early = action("qa-macos-browser-first")
        for step in early[-2:]:
            self.assertIn("fromJSON(inputs.pair).next_pair.followup.id", step["if"])
            self.assertIn("fromJSON(inputs.pair).followup.followup.id", step["if"])
        signed = action("qa-macos-signed-next")
        self.assertIn("build_capabilities", signed[-1]["env"]["QA_MACOS_PNPM_READY"])
        jobs = workflow("platforms")
        peers = jobs["execute-macos-native"]
        self.assertIn("macos_batch != '' && 2", peers["with"]["max_parallel"])
        self.assertIn("needs.macos-exports.outputs.runtime_ready == 'true'", peers["if"])
        self.assertNotIn("secrets", peers)
        self.assertIn("test_ci_macos_distribution", str(jobs["tool-contracts"]))
