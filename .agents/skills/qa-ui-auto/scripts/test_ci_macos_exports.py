"""The pinned full producer may consume one unsigned pair after both exports."""
from contextlib import chdir
from copy import deepcopy
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

import yaml

from ci_live_shards import blocked_entries
from qa_ui_auto import ci_job_results, ci_macos_host
from qa_ui_auto.ci_lanes import attach_browsers, lanes, reserve_producer
from qa_ui_auto.ci_macos_browser import producer_pair, verify_pair
from qa_ui_auto.ci_macos_exports import observe, verify_selection
from test_ci_macos_browser import full_release, HEAD

KEY = "d" * 32
ROOT = Path(__file__).resolve().parents[4]


def example():
    p = full_release()
    p["groups"] = [
        dict(id=group, selected_ids=[cid for e in p["entries"] if e["group_id"] == group
                                     for cid in e["selected_ids"]])
        for group in ("macos-native", "macos-browser")
    ]
    p["entries"][4]["capabilities"] = ["display", "release", "ssh", "rdp"]
    p["builds"][0]["capabilities"] = sorted({c for e in p["entries"] if e["mode"] == "native"
                                             for c in e["capabilities"]})
    return p


def artifact(name):
    return dict(name=name, expired=False, workflow_run={"id": 23, "head_sha": HEAD},
                digest="sha256:" + "2" * 64, size_in_bytes=20)


class ProducerPairTests(unittest.TestCase):
    def test_one_unsigned_native_and_browser_pair_remain_on_the_producer(self):
        p = example()
        saved = deepcopy(p)
        primary = producer_pair(p, HEAD)
        self.assertEqual(primary["id"], "macos-native-shard-1")
        self.assertEqual(primary["profile"], "release")
        self.assertEqual(primary["build_capabilities"], p["builds"][0]["capabilities"])
        self.assertNotIn("signed-mail", primary["capabilities"])
        self.assertEqual(primary["workers"], 1)
        verify_pair(p, primary, HEAD, "23", "1")
        self.assertEqual(p, saved)
        group = lanes(p, "macos", KEY)
        self.assertTrue(attach_browsers(p, HEAD, group))
        self.assertEqual(primary["followup"], group["early"][0]["followup"])
        original = deepcopy(group)
        self.assertEqual(reserve_producer(p, HEAD, group), primary)
        self.assertIsNone(reserve_producer(p, HEAD, group))
        self.assertEqual(group["early"], original["early"][1:])
        self.assertEqual(group["extra"], original["extra"])
        self.assertEqual(group["shared"], original["shared"])
        self.assertEqual(group["independent"], original["independent"])
        self.assertCountEqual([e["id"] for e in p["entries"]],
                              [key for pair in [primary, *group["early"], *group["extra"]]
                               for key in (pair["id"], pair["followup"]["id"])])
        original["early"][0]["workers"] = 2
        unchanged = deepcopy(original)
        self.assertIsNone(reserve_producer(p, HEAD, original))
        self.assertEqual(unchanged, original)
        for field, bad in (("profile", "debug"), ("id", "macos-native-shard-2"),
                           ("build_capabilities", ["release"]), ("followup", group["extra"][0]["followup"])):
            with self.subTest(field=field), self.assertRaises(ValueError):
                verify_pair(p, {**primary, field: bad}, HEAD, "23", "1")

    def test_unknown_capabilities_or_a_different_plan_never_run_on_the_builder(self):
        p = example()
        for cap in ("mobile", "updater", "legacy-installer", "signed-mail", "unreviewed"):
            changed = deepcopy(p)
            changed["entries"][4]["capabilities"].append(cap)
            changed["builds"][0]["capabilities"].append(cap)
            with self.subTest(cap=cap):
                self.assertIsNone(producer_pair(changed, HEAD))
        for p2 in (dict(p, scope="selected"), dict(p, paired_selection=True),
                   dict(p, native_release=False), dict(p, head="0"*40)):
            self.assertIsNone(producer_pair(p2, HEAD))
        for key, value in (("case_digests", {}), ("selected_ids", ["duplicate", "duplicate"]),
                           ("workers", 2), ("arch", "X64"), ("estimated_seconds", 15000)):
            changed = deepcopy(p)
            changed["entries"][4][key] = value
            with self.subTest(key=key):
                self.assertIsNone(producer_pair(changed, HEAD))
        changed = deepcopy(p)
        changed["builds"][0]["capabilities"].remove("signed-mail")
        self.assertIsNone(producer_pair(changed, HEAD))

    def test_checkouts_and_live_monitor_use_the_original_ids(self):
        plan = example()
        matrix = producer_pair(plan, HEAD)
        env = dict(QA_SERIAL_REQUESTED="true", QA_SERIAL_SHA=HEAD,
                   GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1",
                   QA_SERIAL_MATRIX=json.dumps(matrix), GITHUB_SHA=HEAD)
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env), patch.object(
                sys, "argv", ["ci_macos_host", "verify"]):
            path = Path("qa-ui-auto-report/selection.json")
            path.parent.mkdir()
            path.write_text(json.dumps(plan))
            ci_macos_host.main()
            for bad in (dict(GITHUB_RUN_ID="24"), dict(GITHUB_RUN_ATTEMPT="2"),
                        dict(QA_SERIAL_REQUESTED="false"), dict(QA_SERIAL_SHA="a"*40),
                        dict(QA_SERIAL_MATRIX=json.dumps(dict(matrix, workers=2)))):
                with patch.dict(os.environ, bad), self.assertRaises(SystemExit):
                    ci_macos_host.main()
        entries = {e["id"]: e for e in plan["entries"]}
        a, b = matrix["id"], matrix["followup"]["id"]
        job = dict(name=f"macos-hosts / {a} + {b}", status="in_progress")
        self.assertEqual(blocked_entries(entries, [job]), set())
        job["status"] = "completed"
        self.assertEqual(blocked_entries(entries, [job]), {a, b})
        for status in ("cancelled", "failure", "abandoned"):
            lost = dict(job, conclusion=status)
            self.assertEqual(blocked_entries(entries, [lost]), {a})
            fallback = dict(name=f"execute-macos-browser / {b}", status="in_progress")
            self.assertEqual(blocked_entries(entries, [lost, fallback]), {a})
            fallback["status"] = "completed"
            self.assertEqual(blocked_entries(entries, [lost, fallback]), {a, b})


class IntegrationTests(unittest.TestCase):
    def test_package_fanout_leaves_room_for_arm64_without_cross_platform_success_gates(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        self.assertEqual(jobs["macos-hosts"]["needs"], "plan")
        self.assertEqual(jobs["macos-exports"]["needs"], "plan")
        for platform in ("linux", "windows"):
            self.assertEqual(jobs[f"build-{platform}"]["needs"], "plan")
            for lane in ("shared", "independent"):
                job = jobs[f"packages-{platform}-{lane}"]
                self.assertEqual(job["needs"], ["plan", "tool-contracts"])
                # Tool contracts are skipped on exact selections. A failed
                # contract must still permit independent package evidence.
                self.assertEqual(job["if"], "!cancelled() && needs.plan.result == 'success' && "
                                 "github.event_name != 'pull_request' && "
                                 f"needs.plan.outputs.{platform}_{lane} != ''")
                self.assertIn(f"packages-{platform}-{lane}", jobs["summarize"]["needs"])
        self.assertIn("tool-contracts", jobs["summarize"]["needs"])
        self.assertIn("frontend-contracts", jobs["summarize"]["needs"])

    def test_downstream_checks_use_exports_while_summary_requires_both_jobs(self):
        def jobs(name):
            return yaml.safe_load((ROOT / ".github/workflows" / name).read_text())["jobs"]
        root = jobs("qa-ui-auto-platforms.yml")
        producer = root["macos-hosts"]
        observe = root["macos-exports"]
        self.assertEqual(producer["needs"], "plan")
        self.assertEqual(observe["needs"], "plan")
        self.assertEqual(observe["uses"], "./.github/workflows/qa-macos-exports.yml")
        self.assertIn("!cancelled()", observe["if"])
        self.assertNotIn("needs.frontend-contracts.result", observe["if"])
        self.assertIn("needs.plan.outputs.macos_batch != ''", observe["if"])
        self.assertIn("macos-hosts", root["summarize"]["needs"])
        self.assertIn("macos-exports", root["summarize"]["needs"])
        self.assertIn("test_ci_macos_exports", str(root["tool-contracts"]))
        plan = root["plan"]
        self.assertEqual(plan["outputs"]["macos_host_matrix"], "${{ steps.lanes.outputs.macos_host_matrix }}")
        env = plan["env"]
        for guard in ("workflow_dispatch", "refs/heads/", "inputs.head == github.sha",
                      "inputs.head == github.workflow_sha"):
            self.assertIn(guard, env["QA_INLINE_HOSTS"])
        for job in ("macos-hosts", "macos-exports"):
            self.assertNotIn("secrets", root[job])
        # A broken observer cannot start the browser-only fallback while a
        # successful producer is still executing that same browser shard.
        self.assertIn("macos-hosts", root["execute-macos-browser"]["needs"])
        self.assertNotIn("macos-exports", root["execute-macos-browser"]["needs"])
        for job in ("execute-macos-native", "execute-macos-native-extra", "packages-macos-shared",
                    "packages-macos-independent"):
            self.assertNotIn("macos-hosts", root[job]["needs"])
            self.assertIn("macos-exports", root[job]["needs"])
        gate = jobs("qa-macos-exports.yml")["exports"]
        self.assertEqual(gate["runs-on"], "ubuntu-24.04")
        self.assertFalse(any(step.get("continue-on-error") for step in gate["steps"]))
        self.assertIn("qa_ui_auto.ci_macos_exports", gate["steps"][-1]["run"])
        self.assertEqual(set(gate["outputs"]), {"runtime_ready", "hosts_ready"})
        steps = jobs("qa-ui-auto-entry.yml")["entry"]["steps"]
        batch = next(s for s in steps if s.get("id") == "macos-hosts")
        self.assertIn("inputs.inline_macos_build", batch["if"])
        names = [s.get("name") for s in steps]
        self.assertLess(steps.index(batch), names.index("Start the serial macOS consumer from the clean pinned checkout"))
        browser = next(s for s in steps if s.get("uses") == "./.github/actions/qa-macos-browser-next")
        self.assertIn("steps.runtime-upload.outcome == 'success'", browser["if"])

    def test_missing_export_job_or_late_producer_errors_are_infrastructure_failures(self):
        for producer, gate, observed in [("success", "success", True), ("abandoned", "success", True),
                                         ("failure", "success", True), ("success", "failure", True),
                                         ("success", "skipped", False), ("success", "success", False)]:
            results = {
                "plan": dict(result="success", outputs=dict(macos_batch="required")),
                "macos-hosts": dict(result=producer, outputs=dict(runtime_ready="true", hosts_built="true")),
                "macos-exports": dict(result=gate, outputs=dict(runtime_ready="true", hosts_ready=str(observed).lower())),
            }
            with self.subTest(producer=producer, gate=gate, observed=observed), TemporaryDirectory() as tmp, \
                    chdir(tmp), patch.dict(os.environ, QA_JOB_RESULTS=json.dumps(results),
                                           GITHUB_STEP_SUMMARY="step.md", QA_MACOS_BATCH_REQUIRED="true"):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False, failures=[], infrastructure_errors=[])))
                complete = producer == gate == "success" and observed
                self.assertEqual(ci_job_results.main(), int(not complete))
                summary = json.loads(path.read_bytes())
                self.assertIs(summary["report_ok"], complete)
                self.assertIs(summary["passed"], False)
                self.assertIs(bool(summary["infrastructure_errors"]), not complete)


class MacExportsTests(unittest.TestCase):
    def test_validate_batch_selection_identity_and_full_producer_matrix(self):
        p = example()
        pair = producer_pair(p, HEAD)
        args = dict(sha=HEAD, run="23", attempt="1", key=KEY, producer=pair)
        name, hosts, runtime = verify_selection(p, **args)
        self.assertEqual(name, f"macos-hosts / {pair['id']} + {pair['followup']['id']}")
        self.assertEqual(runtime, "runtime-native-build-macos-arm64-release-" + KEY)
        self.assertEqual(hosts, {f"unsigned-module-darwin-aarch64-{KEY}-mail",
                                 f"unsigned-module-darwin-aarch64-{KEY}-screenshot"})
        classic, targets, archive = verify_selection(p, **dict(args, producer=None))
        self.assertEqual((classic, targets, archive),
                         ("macos-hosts / native-build-macos-arm64-release", hosts, runtime))
        for bad in (dict(sha="1"*40), dict(run="24"), dict(attempt="2"), dict(key=""),
                    dict(producer=dict(pair, capabilities=["release"])), dict(producer={})):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                verify_selection(p, **{**args, **bad})

    def test_wait_for_exact_exports_without_waiting_for_the_first_test_to_finish(self):
        client = Mock(run_id="23")
        plan = example()
        pair = producer_pair(plan, HEAD)
        name, hosts, runtime = verify_selection(plan, sha=HEAD, run="23", attempt="1", key=KEY, producer=pair)
        job = dict(name=name, head_sha=HEAD, status="in_progress", run_attempt=1, conclusion=None)
        pause = Mock()
        publish = Mock()
        client.listing.side_effect = [
            [artifact(runtime)], [artifact("wrong")], [job], [artifact(n) for n in hosts]]
        observe(client, plan, name, hosts, runtime, publish=publish, sleep=pause)
        pause.assert_called_once()
        self.assertEqual([c.args[0] for c in publish.call_args_list], ["runtime_ready", "hosts_ready"])
        for data, expected in [([[], [dict(job, status="completed", conclusion="cancelled")]], []),
                               ([[artifact(runtime)], [], [dict(job, status="completed", conclusion="failure")]],
                                ["runtime_ready"]),
                               ([[dict(artifact(runtime), digest=None)]], [])]:
            with self.subTest(expected=expected):
                publish.reset_mock()
                client.listing.side_effect = data
                with self.assertRaises(ValueError):
                    observe(client, plan, name, hosts, runtime, publish=publish, sleep=pause)
                self.assertEqual([c.args[0] for c in publish.call_args_list], expected)
