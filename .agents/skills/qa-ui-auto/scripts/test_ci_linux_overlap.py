"""Stage two Linux matrices without editing a selected shard or its inputs."""
from copy import deepcopy
from contextlib import chdir
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import yaml

from ci_live_shards import blocked_entries
from qa_ui_auto import ci_job_results
from qa_ui_auto.ci_lanes import lanes
from qa_ui_auto.ci_macos_host import MATRIX_FIELDS
from qa_ui_auto.ci_sharding import schedule, validate_partition
from qa_ui_auto.linux_profiles import LINUX_PROFILES
from test_ci_sharding import cases, entry


def full_plan():
    desktops = []
    ids = ["long1", "pre", "long2", "signed1", "signed2"]
    durations = dict(zip(ids, (7200, 10, 7190, 3300, 3500)))
    fixtures = {"signed1": ["module_signed_mail_archive"],
                "signed2": ["module_signed_mail_archive", "module_signed_screenshot_archive"]}
    costs = {}
    for name, profile in LINUX_PROFILES.items():
        row = dict(entry(ids, platform="linux"), id=name, runner=profile.runner,
                   linux_profile=name, desktop=profile.identity(name))
        desktops.append(row)
        costs[name] = durations
        dual = dict(row, id=name + "-dual-display", selected_ids=["small"], case_digests={"small": "sha"})
        desktops.append(dual)
    rows, groups, builds = schedule(desktops, cases(ids + ["small"], fixtures),
                                    {"long2": ["pre"]}, scope="all", costs=costs)
    validate_partition(groups, rows)
    return dict(scope="all", entries=rows, builds=builds, groups=groups)


class LinuxOverlapTests(unittest.TestCase):
    def test_reuse_four_frontend_slots_and_assign_one_long_then_one_signed_shard(self):
        plan = full_plan()
        original = deepcopy(plan)
        out = lanes(plan, "linux", "run")
        self.assertEqual(plan, original)
        self.assertFalse(out["extra"])
        self.assertEqual([r["module"] for r in out["shared"]], ["mail"])
        self.assertEqual([r["module"] for r in out["independent"]], ["screenshot"])
        self.assertEqual(len(out["early"]), 12)
        self.assertEqual(len(out["overlap"]), 8)
        expected = [{k: e[k] for k in MATRIX_FIELDS} for e in plan["entries"]]
        self.assertCountEqual(out["early"] + out["overlap"], expected)
        for name in ("early", "overlap"):
            queue = out[name]
            self.assertTrue(all("signed-mail" not in r["capabilities"] for r in queue[:4]))
            self.assertTrue(all("signed-mail" in r["capabilities"] for r in queue[4:8]))
            self.assertTrue(all(r["workers"] == 1 for r in queue))
        self.assertTrue(all(r["id"].endswith("-dual-display") for r in out["early"][8:]))

    def test_small_or_uneven_selections_keep_package_gating(self):
        for change in ("scope", "profiles", "cost", "signed"):
            plan = full_plan()
            if change == "scope":
                plan["scope"] = "smoke"
            elif change == "profiles":
                plan["entries"] = plan["entries"][5:]
            elif change == "cost":
                for e in plan["entries"]:
                    e["estimated_seconds"] = 10
            else:
                plan["entries"] = [e for e in plan["entries"] if "signed1" not in e["selected_ids"]]
            with self.subTest(change=change):
                out = lanes(plan, "linux", "run")
                self.assertFalse(out["overlap"])
                self.assertTrue(out["extra"])
                self.assertTrue(all("signed-mail" in r["capabilities"] for r in out["extra"]))
                self.assertTrue(all("signed-mail" not in r["capabilities"] for r in out["early"]))

    def test_matrix_only_waits_for_capacity_and_uses_the_original_execution_workflow(self):
        root = Path(__file__).resolve().parents[4]
        jobs = yaml.safe_load((root / ".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        name = "execute-linux-native-overlap"
        job = jobs[name]
        self.assertEqual(job["needs"], ["plan", "build-linux", "frontend-contracts"])
        self.assertIn("!cancelled()", job["if"])
        self.assertIn("needs.build-linux.result == 'success'", job["if"])
        self.assertIn("needs.plan.outputs.linux_overlap != ''", job["if"])
        self.assertNotIn("frontend-contracts.result", job["if"])
        self.assertEqual(job["uses"], jobs["execute-linux-native-extra"]["uses"])
        expected = dict(jobs["execute-linux-native-extra"]["with"], matrix="${{ needs.plan.outputs.linux_overlap }}")
        self.assertEqual(job["with"], expected)
        self.assertEqual(job["with"]["max_parallel"], 4)
        self.assertIn(name, jobs["summarize"]["needs"])
        collect = next(s for s in jobs["summarize"]["steps"] if s.get("name") == "Include supporting job results")
        self.assertEqual(collect["env"]["QA_LINUX_OVERLAP_REQUIRED"], "${{ needs.plan.outputs.linux_overlap != '' }}")
        self.assertEqual(jobs["plan"]["outputs"]["linux_overlap"], "${{ steps.lanes.outputs.linux_overlap }}")
        self.assertIn("test_ci_linux_overlap", str(jobs["tool-contracts"]))
        row = lanes(full_plan(), "linux", "run")["overlap"][0]
        execution = {"name": name + " / " + row["id"], "status": "in_progress"}
        self.assertFalse(blocked_entries({row["id"]: row}, [execution]))
        execution["status"] = "completed"
        self.assertEqual(blocked_entries({row["id"]: row}, [execution]), {row["id"]})

    def test_missing_or_skipped_second_matrix_is_an_infrastructure_failure(self):
        name = "execute-linux-native-overlap"
        for status in ("skipped", "failure", "cancelled", "success", None):
            jobs = {name: {"result": status}} if status else {}
            with self.subTest(status=status), TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                    os.environ, QA_JOB_RESULTS=json.dumps(jobs), GITHUB_STEP_SUMMARY="step.md",
                    QA_LINUX_OVERLAP_REQUIRED="true", QA_MACOS_BATCH_REQUIRED="false"):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False, infrastructure_errors=[], failures=[])))
                self.assertEqual(ci_job_results.main(), int(status != "success"))
                result = json.loads(path.read_bytes())
                self.assertFalse(result["passed"])
                self.assertEqual(result["report_ok"], status == "success")
                if status != "success":
                    self.assertEqual(result["infrastructure_errors"][0]["entry"], name)
