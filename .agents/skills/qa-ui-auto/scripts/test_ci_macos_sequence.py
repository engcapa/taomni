"""The full ARM64 signed sequence preserves two native and two browser receipts."""
from contextlib import chdir
from copy import deepcopy
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import yaml

from ci_live_shards import blocked_entries
from qa_ui_auto import ci_lanes, ci_macos_browser
from qa_ui_auto.ci_macos_browser import signed_sequence, verify_pair
from qa_ui_auto.ci_sharding import MATRIX_FIELDS
from qa_ui_auto.ci_signed_inputs import MODULES, input_paths
from test_ci_macos_exports import HEAD, KEY, ROOT, example


def fixture():
    plan = example()
    common = ["display", "rdp", "release", "signed-roster"]
    first, second = plan["entries"][-2:]
    first["capabilities"] = common + ["first-upgrade-installer", "vnc", "signed-local-rdp-lifecycle"]
    first["capabilities"] += sorted(MODULES.keys() - {"signed-local-vnc", "signed-rdp"})
    second["capabilities"] = common + ["legacy-installer", "signed-local-vnc-lifecycle", *MODULES]
    first["estimated_seconds"] = second["estimated_seconds"] = 2900
    return sync_build(plan)


def sync_build(plan):
    plan["builds"][0]["capabilities"] = sorted(
        {c for row in plan["entries"] if row["mode"] == "native" for c in row["capabilities"]})
    return plan


def write_plan(plan):
    path = Path("qa-ui-auto-report/selection.json")
    path.parent.mkdir()
    path.write_text(json.dumps(plan))
    return path.resolve().parent


def run_planner(plan, *, pinned=True, release="", recipes=""):
    env = dict(GITHUB_OUTPUT="out", GITHUB_SHA=HEAD, QA_ARTIFACT_KEY=KEY, QA_PINNED_MAIL="false",
               QA_INLINE_HOSTS=str(pinned).lower(), QA_FIRST_RELEASE_RUN=release, QA_ARM64_REUSE=recipes)
    with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env):
        write_plan(plan)
        ci_lanes.main()
        values = dict(line.split("=", 1) for line in Path("out").read_text().splitlines())
    return {key: json.loads(value)["include"] if value else [] for key, value in values.items()
            if key in {"macos_extra", "macos_early", "macos_host_matrix", "macos_independent", "macos_shared"}}


def action(name):
    return yaml.safe_load((ROOT / ".github/actions" / name / "action.yml").read_text())["runs"]["steps"]


def workflow(name):
    return yaml.safe_load((ROOT / f".github/workflows/qa-ui-auto-{name}.yml").read_text())["jobs"]


class SequenceTests(unittest.TestCase):
    def test_three_separate_unprivileged_machines_preserve_all_eight_original_entries(self):
        plan = fixture()
        original = deepcopy(plan)
        result = run_planner(plan)
        self.assertEqual(plan, original)
        self.assertEqual((len(result["macos_shared"]), len(result["macos_independent"])), (18, 2))
        first, = result["macos_host_matrix"]
        other, = result["macos_early"]
        pair, = result["macos_extra"]
        self.assertEqual(pair, signed_sequence(plan, HEAD))
        self.assertEqual(pair["id"], "macos-native-shard-3")
        self.assertEqual(pair["next_pair"]["id"], "macos-native-shard-4")
        self.assertEqual(pair["next_pair"]["followup"]["workers"], 1)
        restored = []
        for row in (first, other, pair, pair["next_pair"]):
            verify_pair(plan, row, HEAD, "23", "1")
            restored.extend([{k: row[k] for k in MATRIX_FIELDS}, row["followup"]])
        self.assertCountEqual(restored, [{k: e[k] for k in MATRIX_FIELDS} for e in plan["entries"]])
        for opts in (dict(pinned=False), dict(release="99")):
            fallback = run_planner(plan, **opts)
            self.assertEqual(len(fallback["macos_extra"]), 2)
            self.assertFalse(any("next_pair" in row for row in fallback["macos_extra"]))
            for phase in ("macos_shared", "macos_independent"):
                self.assertEqual(result[phase], fallback[phase])

    def test_unknown_setup_or_excess_time_retains_the_original_two_allocations(self):
        for idx, cap in [(-1, "updater"), (-1, "mobile"), (-1, "signed-unknown"), (-1, "first-upgrade-installer"),
                         (-2, "ssh_posix"), (-2, "signed-rdp"), (-2, "audio")]:
            plan = fixture()
            plan["entries"][idx]["capabilities"].append(cap)
            with self.subTest(cap=cap):
                self.assertIsNone(signed_sequence(sync_build(plan), HEAD))
        plan = fixture()
        plan["entries"][-1]["estimated_seconds"] = 8000
        self.assertIsNone(signed_sequence(plan, HEAD))
        self.assertEqual(len(run_planner(plan)["macos_extra"]), 2)
        for changes in [dict(macos_runner="macos-15-intel"), dict(scope="selected"), dict(head="e"*40),
                        dict(native_release=False), dict(module_profile="full"), dict(paired_selection=True)]:
            self.assertIsNone(signed_sequence(dict(fixture(), **changes), HEAD))
        modified = fixture()
        modified["entries"][-1]["case_digests"] = {}
        self.assertIsNone(signed_sequence(modified, HEAD))

    def test_only_exact_matrices_can_be_combined_or_executed(self):
        plan = fixture()
        sequence = signed_sequence(plan, HEAD)
        first = sequence.copy()
        second = first.pop("next_pair")
        for rows in [[second], [first, first], [first, dict(second, workers=3)], [second, first, second]]:
            groups = dict(extra=rows)
            saved = deepcopy(groups)
            self.assertFalse(ci_lanes.combine_signed_pairs(plan, HEAD, groups, ""))
            self.assertEqual(groups, saved)
        for path in [(), ("next_pair",), ("followup",), ("next_pair", "followup")]:
            wrong = deepcopy(sequence)
            target = wrong
            for key in path:
                target = target[key]
            target["workers"] = 3
            with self.subTest(path=path), self.assertRaises(ValueError):
                verify_pair(plan, wrong, HEAD, "23", "1")
        for sha, run, attempt in [(HEAD, "23", "2"), (HEAD, "24", "1"), ("e"*40, "23", "1")]:
            with self.assertRaises(ValueError):
                verify_pair(plan, sequence, sha, run, attempt)

    def test_live_monitor_waits_for_all_four_uploads_until_the_actual_job_ends(self):
        plan = fixture()
        row = signed_sequence(plan, HEAD)
        ids = [item["id"] for pair in (row, row["next_pair"]) for item in (pair, pair["followup"])]
        job = dict(name="execute-macos-native-extra / " + " + ".join(ids), status="in_progress")
        host = dict(name="macos-hosts / first", status="in_progress")
        skipped = dict(name="execute-macos-browser", status="completed", conclusion="skipped")
        entries = {e["id"]: e for e in plan["entries"]}
        self.assertFalse(blocked_entries(entries, [host, skipped, job]))
        job["status"] = "completed"
        self.assertEqual(blocked_entries(entries, [host, skipped, job]), set(ids))


class CheckoutTests(unittest.TestCase):
    def test_verify_rejects_stale_packages_and_changed_paths_after_fresh_checkout(self):
        plan = fixture()
        pair = signed_sequence(plan, HEAD)
        with TemporaryDirectory() as tmp, chdir(tmp), patch.object(sys, "argv", ["browser", "verify-next"]):
            root = write_plan(plan)
            paths = input_paths(root)
            self.assertEqual(len(paths), 21)
            paths["QA_LEGACY_INSTALLER_DIR"] = root / "legacy-installer-input"
            env = {k: str(v) for k, v in paths.items()}
            env.update(RUNNER_OS="macOS", RUNNER_ARCH="ARM64", QA_WORKFLOW_SHA=HEAD, GITHUB_SHA=HEAD,
                       GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_FIRST_RELEASE_RUN="",
                       QA_BROWSER_PAIR=json.dumps(pair), QA_ARTIFACT_KEY=KEY)
            with patch.dict(os.environ, env):
                ci_macos_browser.main()
                for key, value in [("RUNNER_ARCH", "X64"), ("RUNNER_OS", "Linux"), ("QA_WORKFLOW_SHA", "f"),
                                   ("QA_FIRST_RELEASE_RUN", "123"), ("QA_ARTIFACT_KEY", "bad"),
                                   ("QA_BROWSER_PAIR", json.dumps(pair["next_pair"]))]:
                    with patch.dict(os.environ, {key: value}), self.assertRaises(ValueError):
                        ci_macos_browser.main()
                for name, path in paths.items():
                    with patch.dict(os.environ, {name: str(root)}), self.assertRaisesRegex(ValueError, name):
                        ci_macos_browser.main()
                    path.mkdir()
                    with self.assertRaisesRegex(ValueError, name):
                        ci_macos_browser.main()
                    path.rmdir()
                path.symlink_to(root / "missing")
                with self.assertRaisesRegex(ValueError, "QA_LEGACY_INSTALLER_DIR"):
                    ci_macos_browser.main()

    def test_pinned_guards_reports_and_legacy_setup_are_all_required(self):
        jobs = workflow("platforms")
        self.assertIn("test_ci_macos_sequence", str(jobs["tool-contracts"]))
        self.assertEqual(jobs["plan"]["env"]["QA_FIRST_RELEASE_RUN"], "${{ inputs.first_release_run }}")
        entry = workflow("entry")["entry"]
        self.assertIn("matrix.next_pair.followup.id", entry["name"])
        steps = entry["steps"]
        call = next(s for s in steps if s.get("uses") == "./.github/actions/qa-macos-signed-next")
        previous = next(s for s in steps if s.get("uses") == "./.github/actions/qa-macos-browser-next")
        self.assertLess(steps.index(previous), steps.index(call))
        for condition in ("!cancelled()", "inputs.first_release_run == ''", "inputs.head == github.workflow_sha",
                          "runner.os == 'macOS'", "env.QA_BRANCH_ARTIFACTS == 'true'", "!inputs.inline_macos_build"):
            self.assertIn(condition, call["if"])
        self.assertNotIn("continue-on-error", call)
        followup = action("qa-macos-signed-next")
        self.assertNotIn("secrets.", str(followup))
        self.assertFalse(any(s.get("continue-on-error") for s in followup))
        checkout = next(s for s in followup if s.get("uses") == "actions/checkout@v4")
        self.assertEqual(checkout["with"], {"ref": "${{ inputs.head }}", "clean": True, "persist-credentials": False})
        checks = ["mv qa-ui-auto-report", "actions/checkout@v4", "test ! -e qa-ui-auto-report",
                  "qa-selection-", "ci_macos_browser verify-next", "setup_screenshot_ocr.py", "ci_services.py",
                  "voice-fixture.py", "legacy_release", "qa-wait-artifact", "runtime-${{", "ci_execute.py",
                  "stage_screenshot_artifacts.py", "actions/upload-artifact", "qa-macos-browser-next"]
        order = [next(i for i, step in enumerate(followup) if item in str(step)) for item in checks]
        self.assertEqual(order, sorted(order))
        waiter = next(s for s in followup if "qa-wait-artifact" in s.get("uses", ""))
        self.assertIn("next_pair.capabilities", waiter["with"]["capabilities"])
        self.assertEqual(waiter["with"]["platform"], "darwin-aarch64")
        self.assertIn("steps.verify.outcome == 'success'", followup[-1]["if"])
        self.assertIn("next_pair", followup[-1]["with"]["pair"])
        for prefix in ("qa-", "diagnostics-"):
            def upload(flow):
                return next(s for s in flow if s.get("uses") == "actions/upload-artifact@v4"
                            and s["with"]["name"].startswith(prefix + "${{"))
            original, second = upload(steps), upload(followup)
            self.assertEqual(second["if"], "always()")
            for field in ("name", "path", "include-hidden-files", "retention-days"):
                new = str(second["with"][field]).replace("fromJSON(inputs.sequence).next_pair.id", "matrix.id")
                self.assertEqual(new, str(original["with"][field]))
            if prefix == "qa-":
                self.assertEqual(second["with"]["if-no-files-found"], "error")
