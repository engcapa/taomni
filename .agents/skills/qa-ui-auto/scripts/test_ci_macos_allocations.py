"""Exercise both warm ARM64 allocations without launching any product process."""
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
from qa_ui_auto import ci_job_results, ci_macos_browser, ci_macos_exports, ci_macos_host
from qa_ui_auto.ci_lanes import attach_browsers, attach_signed_pairs, combine_signed_pairs, lanes, reserve_producer
from qa_ui_auto.ci_macos_browser import host_sequences, verify_pair
from qa_ui_auto.ci_sharding import MATRIX_FIELDS
from qa_ui_auto.ci_signed_inputs import input_paths
from test_ci_macos_sequence import HEAD, KEY, action, fixture, run_planner, sync_build, workflow, write_plan


def example():
    plan = fixture()
    plan["entries"][4]["capabilities"].append("legacy-mail-imap")
    plan["entries"][4]["estimated_seconds"] = 6800
    return sync_build(plan)


def original_rows(sequence):
    for pair in (sequence, sequence["next_pair"]):
        yield {k: pair[k] for k in MATRIX_FIELDS}
        yield pair["followup"]


def args(plan, producer):
    return dict(sha=plan["head"], run="23", attempt="1", key=KEY, producer=producer)


def matrix(pair):
    return json.dumps({"include": [pair]})


class AllocationTests(unittest.TestCase):
    def test_only_the_matching_warm_layout_may_reuse_both_machines(self):
        plan = example()
        saved = deepcopy(plan)
        actual = run_planner(plan, recipes="rdp,plain")
        cold = run_planner(plan)
        self.assertEqual(actual["macos_extra"], [])
        producer, = actual["macos_host_matrix"]
        peer, = actual["macos_early"]
        self.assertEqual((producer, peer), host_sequences(plan, HEAD))
        self.assertEqual(producer["next_pair"]["id"], "macos-native-shard-4")
        self.assertEqual(peer["next_pair"]["id"], "macos-native-shard-3")
        self.assertEqual(producer["next_pair"]["followup"]["workers"], 1)
        self.assertEqual(peer["next_pair"]["followup"]["workers"], 2)
        self.assertEqual(plan, saved)
        for name in ("macos_shared", "macos_independent"):
            self.assertEqual(actual[name], cold[name])
        self.assertCountEqual([*original_rows(producer), *original_rows(peer)],
                              [{k: e[k] for k in MATRIX_FIELDS} for e in plan["entries"]])
        for request in [dict(recipes="plain"), dict(recipes="rdp", pinned=False),
                        dict(recipes="rdp", release="88"), dict(recipes="")]:
            result = run_planner(plan, **request)
            self.assertTrue(result["macos_extra"])
            self.assertFalse(any("next_pair" in r for r in result["macos_host_matrix"] + result["macos_early"]))
        # The same RDP hint cannot stand in for a separate signed Mail binary.
        incompatible = example()
        incompatible["entries"][4]["capabilities"].remove("legacy-mail-imap")
        self.assertTrue(run_planner(sync_build(incompatible), recipes="rdp")["macos_extra"])
        stale = example()
        stale["entries"][5]["capabilities"].append("legacy-installer")
        self.assertIsNone(host_sequences(sync_build(stale), HEAD))

    def test_browser_first_preflight_requires_a_same_attempt_arm64_peer(self):
        plan = example()
        first, peer = host_sequences(plan, HEAD)
        env = dict(GITHUB_SHA=HEAD, GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_WORKFLOW_SHA=HEAD,
                   QA_BROWSER_PAIR=json.dumps(peer), QA_FIRST_RELEASE_RUN="", QA_ARTIFACT_KEY=KEY,
                   RUNNER_OS="macOS", RUNNER_ARCH="ARM64")
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env), patch.object(
                sys, "argv", ["browser", "verify-first"]):
            write_plan(plan)
            ci_macos_browser.main()
            for changes in (dict(RUNNER_ARCH="X64"), dict(RUNNER_OS="Linux"), dict(QA_FIRST_RELEASE_RUN="1"),
                            dict(GITHUB_RUN_ATTEMPT="2"), dict(GITHUB_RUN_ID="24"), dict(QA_WORKFLOW_SHA="b"*40),
                            dict(QA_ARTIFACT_KEY="wrong"), dict(QA_BROWSER_PAIR=json.dumps(first))):
                with self.subTest(changes=changes), patch.dict(os.environ, changes), self.assertRaises(ValueError):
                    ci_macos_browser.main()
            for preview in (peer["followup"], peer["next_pair"]["followup"]):
                with patch.dict(preview, capabilities=["ssh"]), self.assertRaisesRegex(ValueError, "shared service"):
                    ci_macos_browser.verify_first(peer, env)

    def test_browser_first_call_is_pinned_and_does_not_duplicate_either_upload(self):
        task = workflow("entry")["entry"]
        self.assertIn("matrix.browsers_first && format", task["name"])
        steps = task["steps"]
        def call(name):
            step, = [s for s in steps if s.get("uses") == "./.github/actions/" + name]
            return step
        early = call("qa-macos-browser-first")
        late = call("qa-macos-browser-next")
        self.assertEqual(early["with"], late["with"])
        self.assertIn("!matrix.browsers_first", late["if"])
        self.assertNotIn("continue-on-error", early)
        for guard in ("matrix.browsers_first", "runner.os == 'macOS'", "inputs.operation == 'run'",
                      "!inputs.inline_macos_build", "inputs.first_release_run == ''",
                      "env.QA_BRANCH_ARTIFACTS == 'true'", "inputs.head == github.workflow_sha"):
            self.assertIn(guard, early["if"])
        self.assertLess(steps.index(call("qa-runtime")), steps.index(early))
        for name in ("Mobile Chromium cache", "Prepare local service packages", "Run selected cases"):
            step = next(s for s in steps if s.get("name") == name)
            self.assertLess(steps.index(early), steps.index(step))
        sequence = action("qa-macos-browser-first")
        self.assertNotIn("secrets.", str(sequence))
        self.assertFalse(any("continue-on-error" in step for step in sequence))
        self.assertIn("verify-first", sequence[0]["run"])
        calls = [s for s in sequence if s.get("uses") == late["uses"]]
        self.assertEqual(calls, [sequence[1], sequence[3]])
        second = "${{ toJSON(fromJSON(inputs.pair).next_pair || fromJSON(inputs.pair).followup) }}"
        for i, pair in enumerate(("${{ inputs.pair }}", second)):
            self.assertEqual(calls[i]["with"], dict(head="${{ inputs.head }}",
                             artifact_key="${{ inputs.artifact_key }}", pair=pair))
            cleanup = sequence[2*i + 2]
            self.assertIn("retain.sh", cleanup["run"])
            self.assertIn("followup.id", cleanup["env"]["QA_PREVIEW_ID"])
            self.assertEqual("next_pair" in cleanup["env"]["QA_PREVIEW_ID"], bool(i))
        signed = action("qa-macos-signed-next")
        self.assertIn("!fromJSON(inputs.sequence).browsers_first", signed[-1]["if"])

    def test_early_checkout_retention_needs_the_original_selection_and_one_receipt(self):
        import subprocess
        from test_ci_macos_exports import ROOT
        script = ROOT / ".github/actions/qa-macos-browser-first/retain.sh"
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            temp = root / "temp"
            temp.mkdir()
            report = root / "qa-ui-auto-report"
            report.mkdir()
            (report / "selection.json").write_text("original")
            for n in (3, 2):
                label = f"macos-browser-shard-{n}"
                env = dict(os.environ, RUNNER_TEMP=str(temp), QA_PREVIEW_ID=label)
                def retain():
                    return subprocess.run(["bash", str(script)], env=env, cwd=root, capture_output=True)
                second = report / "second-checkout"
                nested = second / "qa-ui-auto-report"
                folder = nested / label / "run-1"
                folder.mkdir(parents=True)
                (nested / "selection.json").write_text("other")
                (folder / "runner_receipt.json").write_text("test")
                self.assertNotEqual(retain().returncode, 0)
                (nested / "selection.json").write_text("original")
                other = folder.with_name("run-2")
                other.mkdir()
                (other / "runner_receipt.json").write_text("duplicate")
                self.assertNotEqual(retain().returncode, 0)
                (other / "runner_receipt.json").unlink()
                (folder / "runner_receipt.json").unlink()
                self.assertNotEqual(retain().returncode, 0)
                (folder / "runner_receipt.json").write_text(label)
                screenshots = temp / "taomni-qa-artifacts"
                screenshots.mkdir()
                (screenshots / "fixture.txt").write_text(label)
                result = retain()
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertFalse(second.exists())
                self.assertFalse(screenshots.exists())
                self.assertEqual((report / "selection.json").read_text(), "original")
                saved, = temp.glob(f"*/second-checkout/qa-ui-auto-report/{label}/run-1/runner_receipt.json")
                self.assertEqual(saved.read_text(), label)
                self.assertEqual((saved.parents[4] / "taomni-qa-artifacts/fixture.txt").read_text(), label)

    def test_budget_includes_the_build_and_both_browser_followups(self):
        for idx in (4, 5):
            plan = example()
            plan["entries"][idx]["estimated_seconds"] = 8500 if idx == 4 else 8600
            self.assertIsNone(host_sequences(plan, HEAD))
            self.assertEqual(len(run_planner(plan, recipes="rdp")["macos_extra"]), 1)
        plan = example()
        groups = lanes(plan, "macos", KEY)
        self.assertTrue(attach_browsers(plan, HEAD, groups))
        primary = reserve_producer(plan, HEAD, groups)
        self.assertTrue(combine_signed_pairs(plan, HEAD, groups, ""))
        for name in ("early", "extra"):
            wrong = deepcopy(groups)
            wrong[name][0]["followup"]["workers"] = 3
            before = deepcopy(wrong)
            self.assertIsNone(attach_signed_pairs(plan, HEAD, wrong, primary, {"rdp"}))
            self.assertEqual(wrong, before)

    def test_producer_and_all_four_entries_are_verified_by_their_owners(self):
        plan = example()
        first, second = host_sequences(plan, HEAD)
        by_id = {e["id"]: e for e in plan["entries"]}
        for lane, pair in (("macos-hosts", first), ("execute-macos-native", second)):
            verify_pair(plan, pair, HEAD, "23", "1")
            labels = [row["id"] for row in original_rows(pair)]
            job = dict(name=lane + " / " + " + ".join(labels), status="in_progress")
            self.assertFalse(blocked_entries(by_id, [job]))
            job.update(status="completed", conclusion="success")
            self.assertEqual(blocked_entries(by_id, [job]), set(labels))
            for replacement in (dict(pair, next_pair=pair), dict(pair, workers=2)):
                with self.assertRaises(ValueError):
                    verify_pair(plan, replacement, HEAD, "23", "1")
            with self.assertRaises(ValueError):
                verify_pair(plan, pair, HEAD, "23", "2")
        label, hosts, runtime = ci_macos_exports.verify_selection(plan, **args(plan, first))
        self.assertEqual(label, "macos-hosts / " + " + ".join(row["id"] for row in original_rows(first)))
        self.assertEqual(len(hosts), 15)
        self.assertEqual(runtime, f"runtime-{first['build_id']}-{KEY}")
        for bad in (second, dict(first, next_pair=second["next_pair"])):
            with self.assertRaises(ValueError):
                ci_macos_exports.verify_selection(plan, **args(plan, bad))

    def test_host_verification_and_each_fresh_checkout_restore_all_input_roots(self):
        plan = example()
        first, second = host_sequences(plan, HEAD)
        env = dict(QA_SERIAL_REQUESTED="true", QA_SERIAL_SHA=HEAD, QA_SERIAL_MATRIX=json.dumps(first),
                   GITHUB_SHA=HEAD, GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_WORKFLOW_SHA=HEAD,
                   QA_FIRST_RELEASE_RUN="", QA_ARTIFACT_KEY=KEY, RUNNER_OS="macOS", RUNNER_ARCH="ARM64")
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env):
            root = write_plan(plan)
            with patch.object(sys, "argv", ["host", "verify"]):
                ci_macos_host.main()
                with patch.dict(os.environ, QA_SERIAL_MATRIX=json.dumps(second)), self.assertRaises(SystemExit):
                    ci_macos_host.main()
            paths = input_paths(root)
            paths["QA_LEGACY_INSTALLER_DIR"] = root / "legacy-installer-input"
            for pair in (first, second):
                out = Path(pair["id"] + ".env")
                with patch.object(sys, "argv", ["browser", "verify-next"]), patch.dict(
                        os.environ, QA_BROWSER_PAIR=json.dumps(pair), GITHUB_ENV=str(out)):
                    ci_macos_browser.main()
                    actual = dict(line.split("=", 1) for line in out.read_text().splitlines())
                    self.assertEqual(actual, {k: str(v) for k, v in paths.items()})
                    with patch.dict(os.environ, actual), self.assertRaisesRegex(ValueError, "stale"):
                        ci_macos_browser.main()
                    paths["QA_SIGNED_MODULE_ROOT"].mkdir()
                    with self.assertRaisesRegex(ValueError, "stale"):
                        ci_macos_browser.main()
                    paths["QA_SIGNED_MODULE_ROOT"].rmdir()

    def test_runtime_release_does_not_certify_candidate_uploads(self):
        plan = example()
        first, second = host_sequences(plan, HEAD)
        env = dict(GITHUB_SHA=HEAD, GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_ARTIFACT_KEY=KEY,
                   GITHUB_REPOSITORY="engcapa/taomni", GITHUB_OUTPUT="out", QA_HOST_MATRIX=matrix(first))
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env):
            write_plan(plan)
            for early in (True, False):
                Path("out").write_text("")
                with patch.dict(os.environ, QA_RUNTIME_ONLY=str(early).lower()), patch.object(
                        ci_macos_exports, "wait_for_exports") as wait:
                    ci_macos_exports.main()
                    lines = Path("out").read_text().splitlines()
                    if early:
                        self.assertEqual(lines, ["runtime_ready=true"])
                        wait.assert_called_once()
                    else:
                        self.assertEqual(lines, ["runtime_ready=true", "hosts_ready=true"])
                        self.assertEqual(len(wait.call_args.args[2]), 15)
                    self.assertEqual(len(wait.call_args_list[0].args[2]), 1)
            with patch.dict(os.environ, QA_RUNTIME_ONLY="true", QA_HOST_MATRIX=""), self.assertRaises(ValueError):
                ci_macos_exports.main()


class GateTests(unittest.TestCase):
    def test_only_the_peer_stages_its_two_independent_previews_before_native_services(self):
        plan = example()
        first, peer = host_sequences(plan, HEAD)
        self.assertNotIn("browsers_first", first)
        self.assertIs(peer["browsers_first"], True)
        self.assertNotIn("browsers_first", peer["next_pair"])
        for pair in (peer, peer["next_pair"]):
            verify_pair(plan, pair, HEAD, "23", "1")
            self.assertEqual(pair["followup"]["workers"], 2)
        for altered in (dict(first, browsers_first=True), dict(peer, browsers_first=False),
                        {k: v for k, v in peer.items() if k != "browsers_first"}):
            with self.assertRaises(ValueError):
                verify_pair(plan, altered, HEAD, "23", "1")
        jobs = self.jobs(plan)
        with patch.dict(os.environ, GITHUB_SHA=HEAD):
            layout = ci_job_results.distributed_shards(plan, jobs["plan"]["outputs"])
        labels = [row["id"] for row in original_rows(peer)]
        order = [labels[i] for i in (1, 3, 0, 2)]
        self.assertEqual(layout["execute-macos-native"], order)
        self.assertEqual(layout["macos-hosts"], [row["id"] for row in original_rows(first)])
        job = dict(name="execute-macos-native / " + " + ".join(order), status="in_progress")
        entries = {e["id"]: e for e in plan["entries"]}
        self.assertFalse(blocked_entries(entries, [job]))
        job["status"] = "completed"
        self.assertEqual(blocked_entries(entries, [job]), set(order))

    def jobs(self, plan):
        producer, peer = host_sequences(plan, HEAD)
        outputs = dict(macos_batch="required", macos_native_browser="true", macos_apple_batch="true",
                       macos_host_matrix=matrix(producer), macos_early=matrix(peer), macos_extra="",
                       macos_shared="required", macos_independent="required")
        jobs = {k: dict(result="success", outputs={}) for k in (
            "plan", "macos-hosts", "macos-exports", "execute-macos-native", "packages-macos-shared",
            "packages-macos-independent", "sftp-contracts", "tool-contracts", "frontend-contracts")}
        jobs["execute-macos-native-extra"] = dict(result="skipped")
        jobs["plan"]["outputs"] = outputs
        jobs["macos-hosts"]["outputs"].update(runtime_ready="true", hosts_built="true")
        jobs["macos-exports"]["outputs"].update(runtime_ready="true")
        jobs["packages-macos-shared"]["outputs"].update(runtime_ready="true", hosts_ready="true", apple_signed="true")
        return jobs

    def verify(self, plan, jobs, *, missing="", success=False):
        entries = [dict(id=row["id"], counts=dict(failed=len(row["selected_ids"])), errors=[])
                   for row in plan["entries"] if row["id"] != missing]
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                os.environ, GITHUB_SHA=HEAD, GITHUB_EVENT_NAME="workflow_dispatch",
                QA_JOB_RESULTS=json.dumps(jobs), GITHUB_STEP_SUMMARY="step"):
            path = write_plan(plan) / "ci-summary.json"
            path.write_text(json.dumps(dict(report_ok=True, passed=False, infrastructure_errors=[],
                                            failures=[], entries=entries)))
            self.assertEqual(ci_job_results.main(), int(not success))
            result = json.loads(path.read_bytes())
            self.assertIs(result["report_ok"], success)
            self.assertIs(result["passed"], False)
            if success:
                self.assertCountEqual(sum(result["macos_shards_by_job"].values(), []), [r["id"] for r in entries])
            else:
                self.assertTrue(result["infrastructure_errors"])

    def test_success_requires_every_job_export_and_all_eight_receipts(self):
        plan = example()
        self.verify(plan, self.jobs(plan), success=True)
        for entry in plan["entries"]:
            with self.subTest(missing=entry["id"]):
                self.verify(plan, self.jobs(plan), missing=entry["id"])
        baseline = self.jobs(plan)
        for name, job in baseline.items():
            if name == "plan":
                continue
            changed = deepcopy(baseline)
            changed[name]["result"] = "success" if job["result"] == "skipped" else "skipped"
            self.verify(plan, changed)
            for key in job.get("outputs", {}):
                changed = deepcopy(baseline)
                changed[name]["outputs"].pop(key)
                self.verify(plan, changed)
        for name in ("macos_host_matrix", "macos_early"):
            jobs = self.jobs(plan)
            jobs["plan"]["outputs"][name] = "invalid"
            self.verify(plan, jobs)

    def test_controller_requires_both_checks_and_an_isolated_signer(self):
        jobs = workflow("platforms")
        self.assertIn("test_ci_macos_allocations", str(jobs["tool-contracts"]))
        hint = next(s for s in jobs["plan"]["steps"] if s.get("id") == "arm64-hint")
        for guard in ("env.QA_INLINE_HOSTS == 'true'", "inputs.scope == 'all'", "inputs.native_release"):
            self.assertIn(guard, hint["if"])
        lanes_step = next(s for s in jobs["plan"]["steps"] if s.get("id") == "lanes")
        self.assertEqual(lanes_step["env"]["QA_ARM64_REUSE"], "${{ steps.arm64-hint.outputs.retained }}")
        self.assertIn("next_pair", jobs["macos-exports"]["with"]["runtime_only"])
        self.assertIn("next_pair", jobs["packages-macos-shared"]["with"]["host_matrix"])
        packages = workflow("platforms")["packages-macos-shared"]
        self.assertNotIn("secrets", jobs["macos-hosts"])
        self.assertNotIn("secrets", jobs["execute-macos-native"])
        import yaml
        from test_ci_macos_exports import ROOT
        group = yaml.safe_load((ROOT / packages["uses"]).read_text())
        self.assertEqual(group["jobs"]["packages"]["needs"], "hosts")
        self.assertIs(group["jobs"]["hosts"]["with"]["runtime_only"], False)
        self.assertNotIn("secrets", group["jobs"]["hosts"])
        self.assertEqual(group[True]["workflow_call"]["outputs"]["hosts_ready"]["value"],
                         "${{ jobs.hosts.outputs.hosts_ready }}")
        first_upgrade = next(s for s in action("qa-macos-signed-next") if "legacy_release" in s.get("run", ""))
        self.assertIn("first-upgrade-installer", first_upgrade["env"]["QA_FIRST_UPGRADE"])
        self.assertEqual(first_upgrade["run"].count("python -m qa_ui_auto.legacy_release"), 2)
        self.assertIn("--first-upgrade", first_upgrade["run"])
