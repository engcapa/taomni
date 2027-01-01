"""A second Mac must use the single export and keep its own selected cases."""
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
from qa_ui_auto import ci_job_results, ci_macos_host, ci_macos_peer, ci_runtime_key
from qa_ui_auto.ci_macos_host import shared_jobs
from qa_ui_auto.ci_macos_peer import wait_runtime
from qa_ui_auto.ci_sharding import schedule, validate_partition
from test_ci_sharding import cases, entry

ROOT = Path(__file__).resolve().parents[4]
SHA = "a" * 40


def make_plan(seconds=33, *, scope="selected", compact=True, shards="auto", linux=True,
              retained=(), rdp=True, signed=False):
    ids = [f"TC-{n:03}" for n in range(50)]
    mac = dict(entry(ids, platform="macos"), arch="ARM64", runner="macos-26",
               case_digests={cid: "f" * 64 for cid in ids}, capabilities=["display", "release"])
    fixtures = {}
    if rdp:
        mac["capabilities"].append("rdp")
        fixtures[ids[-1]] = ["rdp_audio_required"]
    if signed:
        mac["capabilities"].append("signed-mail")
        fixtures[ids[0]] = ["module_signed_mail_archive"]
    jobs = [mac]
    if linux:
        jobs.append(entry(ids, platform="linux"))
    weights = {row["id"]: dict.fromkeys(ids, seconds) for row in jobs}
    e, groups, builds = schedule(jobs, cases(ids, fixtures), {ids[3]: [ids[2]]},
                                 costs=weights, shards=shards, scope=scope, compact_macos=compact,
                                 macos_reuse=retained)
    validate_partition(groups, e)
    return dict(scope=scope, entries=e, groups=groups, builds=builds, head=SHA, native_release=True,
                macos_runner="macos-26", run_id="23", attempt="1")


class MacOSPeerTests(unittest.TestCase):
    def test_heavy_exact_selection_shares_one_producer_with_two_serial_consumers(self):
        plan = make_plan()
        original = deepcopy(plan)
        first, other = shared_jobs(plan, True, SHA)
        self.assertEqual(plan, original)
        self.assertEqual(first["build_id"], other["build_id"])
        self.assertEqual(first["id"], "macos-native-shard-1")
        self.assertEqual(other["id"], "macos-native-shard-2")
        self.assertEqual(other["producer_id"], first["id"])
        self.assertEqual(first["profile"], "release")
        self.assertNotIn("profile", other)
        self.assertEqual(first["build_capabilities"], sorted(set(first["capabilities"] + other["capabilities"])))
        self.assertIn("rdp", first["build_capabilities"])
        self.assertTrue(all(r["workers"] == 1 and r["arch"] == "ARM64" for r in (first, other)))
        self.assertEqual(sum(len(e["selected_ids"]) for e in plan["entries"] if e["platform_key"] == "macos"), 50)
        linked = next(e for e in plan["entries"] if "TC-003" in e["selected_ids"] and e["platform_key"] == "macos")
        self.assertIn("TC-002", linked["selected_ids"])

    def test_avoid_extra_allocation_for_short_mac_only_or_single_shard_requests(self):
        for plan in [make_plan(24), make_plan(linux=False), make_plan(shards="1")]:
            self.assertEqual(len([e for e in plan["entries"] if e["platform_key"] == "macos"]), 1)
            self.assertIsNone(shared_jobs(plan, True, SHA))
        self.assertIsNone(shared_jobs(make_plan(), False, SHA))
        self.assertIsNone(shared_jobs(make_plan(), True, "c" * 40))
        self.assertIsNone(shared_jobs(make_plan(39), True, SHA))
        self.assertIsNone(shared_jobs(make_plan(scope="all"), True, SHA))

    def test_retained_recipe_avoids_the_second_allocation_without_changing_cases(self):
        for rdp, recipe, other in [(True, "rdp", "plain"), (False, "plain", "rdp")]:
            with self.subTest(recipe=recipe):
                cold = make_plan(rdp=rdp)
                for miss in ((other,), ("unknown",), ()):
                    self.assertEqual(make_plan(rdp=rdp, retained=miss), cold)
                for hit in ((recipe,), (other, recipe)):
                    warm = make_plan(rdp=rdp, retained=hit)
                    self.assertEqual(warm["groups"], cold["groups"])
                    self.assertIsNone(shared_jobs(warm, True, SHA))
                    producer = ci_macos_host.serial_matrix(warm, True, SHA)
                    self.assertEqual(producer["id"], "macos-native")
                    self.assertEqual(producer["workers"], 1)
                    self.assertEqual("rdp" in producer["capabilities"], rdp)
                    for key in ("entries", "builds"):
                        def non_mac(p):
                            return [e for e in p[key] if e["platform_key"] != "macos"]
                        self.assertEqual(non_mac(warm), non_mac(cold))
                    expected = {cid: digest for e in cold["entries"] if e["platform_key"] == "macos"
                                for cid, digest in e["case_digests"].items()}
                    self.assertEqual(warm["entries"][0]["case_digests"], expected)
                    self.assertEqual(warm["entries"][0]["selected_ids"], cold["groups"][0]["selected_ids"])

    def test_reuse_does_not_override_explicit_shards_suites_capabilities_or_budgets(self):
        for options in [dict(shards="2"), dict(scope="all"), dict(signed=True), dict(compact=False),
                        dict(seconds=37), dict(seconds=20), dict(linux=False)]:
            with self.subTest(options=options):
                self.assertEqual(make_plan(**options, retained=("plain", "rdp")), make_plan(**options))

    def test_invalid_or_unreviewed_pairs_cannot_share_a_runtime(self):
        for index, change in [(0, dict(arch="X64")), (1, dict(build_id="different")),
                              (0, dict(workers=2)), (1, dict(runner="macos-15")),
                              (1, dict(capabilities=["display","release","signed-mail"])),
                              (1, dict(case_digests={})), (0, dict(shard_index=1)),
                              (1, dict(selected_ids=["TC-000"])), (1, dict(group_id="wrong"))]:
            with self.subTest(change=change):
                plan = make_plan()
                plan["entries"][index].update(change)
                self.assertIsNone(shared_jobs(plan, True, SHA))
        for field, value in (("profile", "debug"), ("arch", "X64"), ("capabilities", ["display", "release"])):
            plan = make_plan()
            plan["builds"][0][field] = value
            self.assertIsNone(shared_jobs(plan, True, SHA))

    def test_wait_uses_the_producer_and_artifact_from_this_run_only(self):
        first, other = shared_jobs(make_plan(), True, SHA)
        client = Mock(run_id="23")
        name = "runtime-" + first["build_id"] + "-key"
        item = dict(name=name, expired=False, workflow_run={"id":23,"head_sha":SHA},
                    digest="sha256:"+"1"*64, size_in_bytes=45)
        producer = dict(name="execute-macos-native / " + first["id"], run_attempt=1, head_sha=SHA,
                        status="in_progress", conclusion=None)
        client.listing.side_effect = [[dict(item, expired=True), dict(item, name=name+"2")],
                                      [dict(producer, name="unrelated", conclusion="cancelled"), producer], [item]]
        pause = Mock()
        wait_runtime(client, other, make_plan(), "key", sleep=pause)
        pause.assert_called_once()
        for bad in [dict(item, workflow_run={"id":33,"head_sha":SHA}), dict(item, digest=None)]:
            client.listing.side_effect = [[bad]]
            with self.assertRaises(ValueError):
                wait_runtime(client, other, make_plan(), "key", sleep=pause)
        client.listing.side_effect = [[], [dict(producer, status="completed", conclusion="cancelled")]]
        with self.assertRaisesRegex(ValueError, "cancelled"):
            wait_runtime(client, other, make_plan(), "key", sleep=pause)
        client.listing.side_effect = [[], [producer]]
        with self.assertRaises(TimeoutError):
            wait_runtime(client, other, make_plan(), "key", sleep=pause, timeout=1, clock=iter([0,0,2]).__next__)

    def test_branch_recipe_hint_is_scoped_to_the_pinned_plan_and_never_restores_an_archive(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        plan = jobs["plan"]
        hint = next(s for s in plan["steps"] if s.get("id") == "arm64-hint")
        select = next(s for s in plan["steps"] if s.get("id") == "plan")
        self.assertLess(plan["steps"].index(hint), plan["steps"].index(select))
        self.assertEqual(plan["env"]["QA_MACOS_RUNNER"], "${{ inputs.macos_runner }}")
        self.assertEqual(select["env"]["QA_ARM64_REUSE"], "${{ steps.arm64-hint.outputs.retained }}")
        for guard in ("env.QA_SERIAL_REQUESTED == 'true'", "inputs.shards == 'auto'",
                      "inputs.head == github.workflow_sha", "contains(inputs.platforms, 'macos')",
                      "contains(inputs.platforms, 'linux')", "contains(inputs.modes, 'native')"):
            self.assertIn(guard, hint["if"])
        action = yaml.safe_load((ROOT / hint["uses"] / "action.yml").read_text())
        output = action["outputs"]["retained"]["value"]
        steps = {s["id"]: s for s in action["runs"]["steps"]}
        self.assertEqual(set(steps), {"probe", "plain", "probe-key", "plain-key"})
        for name, variant, extras in (("probe", "rdp", ["rdp"]), ("plain", "plain", [])):
            self.assertIn(f"steps.{name}.outputs.run-id != '' && '{variant}'", output)
            key = steps[name + "-key"]
            self.assertEqual(key["run"], "python -m qa_ui_auto.ci_runtime_key")
            self.assertEqual(json.loads(key["env"]["QA_BUILD_CAPABILITIES"]), ["display", "release", *extras])
            self.assertEqual(key["env"]["QA_RUNNER"], "${{ env.QA_MACOS_RUNNER }}")
            self.assertEqual(key["env"]["QA_ARCH"], "ARM64")
            self.assertEqual(key["env"]["QA_PROFILE"], "release")
            self.assertEqual(key["env"]["QA_PLATFORM_KEY"], "macos")
            self.assertEqual(steps[name]["uses"], "./.github/actions/qa-branch-artifact")
            self.assertEqual(steps[name]["with"], {"name": "qa-branch-${{ steps." + name + "-key.outputs.key }}"})

    def test_cache_key_uses_the_peer_only_rdp_probe(self):
        plan = make_plan()
        first, peer = shared_jobs(plan, True, SHA)
        self.assertNotIn("rdp", first["capabilities"])
        self.assertIn("rdp", peer["capabilities"])
        env = dict(QA_PLATFORM_KEY="macos", QA_ARCH="ARM64", QA_RUNNER="macos-26", QA_PROFILE="release",
                   QA_BUILD_CAPABILITIES=json.dumps(first["build_capabilities"]), GITHUB_OUTPUT="output")
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env), patch.object(
                ci_runtime_key, "reusable_cache_key", return_value="probe-runtime") as key:
            ci_runtime_key.main()
            self.assertEqual(Path("output").read_text(), "key=probe-runtime\n")
            key.assert_called_once_with(platform_key="macos", arch="ARM64", runner="macos-26", profile="release",
                                        rdp_probe=True, signed_mail=False, modular_release=False)

    def test_wait_retries_transient_observation_failures_but_rejects_duplicate_exports(self):
        plan = make_plan()
        first, other = shared_jobs(plan, True, SHA)
        item = dict(name=f"runtime-{first['build_id']}-key", expired=False, workflow_run={"id": 23, "head_sha": SHA},
                    digest="sha256:" + "1" * 64, size_in_bytes=45)
        client = Mock(run_id="23")
        pause = Mock()
        client.listing.side_effect = [OSError("transient"), [item]]
        wait_runtime(client, other, plan, "key", sleep=pause)
        pause.assert_called_once()
        client.listing.side_effect = [[item, item]]
        with self.assertRaises(ValueError):
            wait_runtime(client, other, plan, "key", sleep=pause)
        client.listing.side_effect = OSError("persistent")
        with self.assertRaises(RuntimeError):
            wait_runtime(client, other, plan, "key", sleep=pause)

    def test_planning_and_both_checkout_verifiers_use_the_same_immutable_inputs(self):
        plan = make_plan()
        first, peer = shared_jobs(plan, True, SHA)
        env = dict(QA_SERIAL_REQUESTED="true", QA_SERIAL_SHA=SHA, GITHUB_SHA=SHA,
                   GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", GITHUB_REPOSITORY="owner/repo",
                   QA_ARTIFACT_KEY="k", GITHUB_OUTPUT="output")
        with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, env):
            path = Path("qa-ui-auto-report/selection.json")
            path.parent.mkdir()
            path.write_text(json.dumps(plan))
            with patch.object(sys, "argv", ["host", "plan"]):
                ci_macos_host.main()
            output = dict(line.split("=", 1) for line in Path("output").read_text().splitlines())
            self.assertEqual(output["enabled"], "true")
            self.assertEqual(json.loads(output["matrix"]), {"include": [first]})
            self.assertEqual(json.loads(output["peer"]), {"include": [peer]})
            with patch.object(sys, "argv", ["host", "verify"]):
                os.environ["QA_SERIAL_MATRIX"] = json.dumps(first)
                ci_macos_host.main()
                os.environ["QA_SERIAL_MATRIX"] = json.dumps(peer)
                with self.assertRaises(SystemExit):
                    ci_macos_host.main()
            with patch.object(ci_macos_peer, "wait_runtime") as wait:
                ci_macos_peer.main()
                self.assertEqual(wait.call_args.args[1:], (peer, plan, "k"))
                for change in (dict(GITHUB_RUN_ID="42"), dict(GITHUB_RUN_ATTEMPT="2"),
                               dict(QA_SERIAL_REQUESTED="false"), dict(GITHUB_SHA="c"*40),
                               dict(QA_SERIAL_MATRIX=json.dumps(first))):
                    with patch.dict(os.environ, change), self.assertRaises(SystemExit):
                        ci_macos_peer.main()
                wait.assert_called_once()

    def test_unexpanded_peer_is_not_terminal_when_standalone_producer_skips(self):
        first, other = shared_jobs(make_plan(), True, SHA)
        name = other["id"]
        skip = dict(name="build-macos", status="completed", conclusion="skipped")
        initial = dict(name="execute-macos-native / " + first["id"], status="completed", conclusion="success")
        peer = dict(name="execute-macos-native-peer / " + name, status="in_progress")
        for jobs in ([skip], [skip, initial], [skip, initial, peer]):
            self.assertEqual(blocked_entries({name: other}, jobs), set())
        peer.update(status="completed", conclusion="cancelled")
        self.assertEqual(blocked_entries({name: other}, [skip, initial, peer]), {name})

    def test_missing_or_skipped_planned_peer_always_fails_infrastructure(self):
        name = "execute-macos-native-peer"
        for status in ("skipped", "failure", "cancelled", "success", None):
            jobs = {"plan": {"result": "success", "outputs": {"macos_peer_matrix": "required"}},
                    "execute-macos-native": {"result": "success"}}
            if status:
                jobs[name] = {"result": status}
            with self.subTest(status=status), TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                    os.environ, QA_JOB_RESULTS=json.dumps(jobs), GITHUB_STEP_SUMMARY="step.md",
                    QA_LINUX_OVERLAP_REQUIRED="false", QA_MACOS_BATCH_REQUIRED="false"):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False, infrastructure_errors=[], failures=[])))
                self.assertEqual(ci_job_results.main(), int(status != "success"))
                summary = json.loads(path.read_bytes())
                self.assertIs(summary["passed"], False)
                self.assertIs(summary["report_ok"], status == "success")
                if status != "success":
                    self.assertEqual(summary["infrastructure_errors"][0]["entry"], name)

    def test_cross_revision_tooling_uses_workflow_code_without_changing_the_build_recipe(self):
        workflow = ROOT / ".github/workflows"
        jobs = yaml.safe_load((workflow / "qa-ui-auto-platforms.yml").read_text())["jobs"]
        contracts = jobs["tool-contracts"]["steps"]
        self.assertEqual(contracts[0]["with"]["ref"], "${{ inputs.head || github.sha }}")
        last = next(s for s in contracts if "test_ci_macos_peer" in s.get("run", ""))
        self.assertIn("test_ci_macos_browser", last["run"])
        pin = contracts[contracts.index(last) - 1]
        self.assertEqual(pin["uses"], "actions/checkout@v4")
        self.assertIn("!= github.workflow_sha", pin["if"])
        self.assertEqual(pin["with"], {"ref": "${{ github.workflow_sha }}", "persist-credentials": False})
        self.assertEqual(jobs["summarize"]["steps"][0]["with"], pin["with"])
        steps = yaml.safe_load((workflow / "qa-ui-auto-entry.yml").read_text())["jobs"]["entry"]["steps"]
        restore = next(s for s in steps if s.get("name") == "Restore entry tooling on older checkouts")
        reuse = next(s for s in steps if s.get("id") == "reusable-key")
        self.assertLess(steps.index(restore), steps.index(reuse))
        self.assertIn("env.QA_DO_BUILD == 'true'", restore["if"])
        self.assertNotIn("runner.os", restore["if"])
        self.assertEqual(restore["with"]["ref"], "${{ github.workflow_sha }}")
        self.assertFalse(restore["with"]["persist-credentials"])
        self.assertIn(".agents/skills/qa-ui-auto/scripts/qa_ui_auto", restore["with"]["sparse-checkout"])
        self.assertIn("inputs.head != github.workflow_sha", reuse["run"])
        self.assertIn(restore["with"]["path"] + "/", reuse["run"])
        self.assertIn("ci_runtime_key.py", reuse["run"])
        self.assertNotIn("PYTHONPATH", reuse["env"])

    def test_released_linux_slot_does_not_gate_success_and_consumer_still_validates_download(self):
        def jobs(name):
            return yaml.safe_load((ROOT / ".github/workflows" / name).read_text())["jobs"]
        main = jobs("qa-ui-auto-platforms.yml")
        peer = main["execute-macos-native-peer"]
        self.assertIn("execute-macos-native-peer", main["summarize"]["needs"])
        self.assertIn("test_ci_macos_peer", str(main["tool-contracts"]))
        self.assertEqual(peer["needs"], ["plan", "build-linux"])
        self.assertIn("!cancelled()", peer["if"])
        self.assertNotIn("needs.build-linux.result", peer["if"])
        self.assertIn("needs.plan.outputs.macos_peer_matrix != ''", peer["if"])
        self.assertNotIn("inline_macos_build", peer["with"])
        self.assertEqual(peer["with"]["matrix"], "${{ needs.plan.outputs.macos_peer_matrix }}")
        self.assertEqual(peer["uses"], main["execute-macos-native"]["uses"])
        self.assertEqual(main["plan"]["outputs"]["macos_peer_matrix"], "${{ steps.macos-serial.outputs.peer }}")
        steps = jobs("qa-ui-auto-entry.yml")["entry"]["steps"]
        wait = next(s for s in steps if "qa_ui_auto.ci_macos_peer" in s.get("run", ""))
        download = next(s for s in steps if s.get("name") == "Download this invocation's verified native runtime")
        self.assertIn("matrix.producer_id", wait["if"])
        self.assertNotIn("continue-on-error", wait)
        self.assertLess(steps.index(wait), steps.index(download))
        self.assertEqual(download["with"]["name"], "runtime-${{ matrix.build_id }}-${{ inputs.artifact_key }}")
        key = next(s for s in steps if s.get("id") == "reusable-key")
        self.assertIn("matrix.build_capabilities || matrix.capabilities", key["env"]["QA_BUILD_CAPABILITIES"])
        self.assertNotIn("secrets.", json.dumps(peer))
