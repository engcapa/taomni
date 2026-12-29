"""Full macOS browser waves must still execute every original shard exactly once."""
from contextlib import chdir
from copy import deepcopy
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import yaml

from ci_live_shards import blocked_entries
from qa_ui_auto import ci_job_results
from qa_ui_auto.ci_lanes import attach_browsers, lanes
from qa_ui_auto.ci_macos_browser import HOSTED_PREVIEWS, pair_browser, pair_native_browser, verify_pair, wait_previews
from qa_ui_auto.ci_macos_host import MATRIX_FIELDS

ROOT = Path(__file__).resolve().parents[4]
HEAD = "f" * 40


def example():
    rows = []
    for idx in range(1, 5):
        rows.append(dict(id=f"macos-browser-shard-{idx}", group_id="macos-browser",
                         mode="browser", platform_key="macos", arch="ARM64", runner="macos-26",
                         linux_profile="", linux_wrapper="", cache_key="macos", rdp_unit_contracts=False,
                         workers=2 if idx < 4 else 1, build_id="", estimated_seconds=3600 if idx < 4 else 900,
                         capabilities=["taoffice-pdf", "taoffice-video"] if idx < 4 else ["ssh", "ssh_posix", "vnc"],
                         selected_ids=[f"TC-{idx}"], case_digests={f"TC-{idx}": "a" * 64}))
    return dict(head=HEAD, run_id="23", attempt="1", scope="all", entries=rows, macos_runner="macos-26")


def full_release():
    plan = example()
    plan["native_release"] = True
    build = "native-build-macos-arm64-release"
    plan["builds"] = [dict(id=build, profile="release", arch="ARM64", runner="macos-26", platform_key="macos",
                           capabilities=["display", "release", "signed-mail", "signed-screenshot"])]
    for index, caps in enumerate((["vnc", "ssh"], ["vnc", "ssh_posix", "mobile"],
                                  ["signed-mail", "signed-screenshot", "vnc"], ["signed-mail"])):
        cid = f"TC-native-{index}"
        plan["entries"].append(dict(id=f"macos-native-shard-{index + 1}", group_id="macos-native",
                             shard_count=4, shard_index=index, mode="native", platform_key="macos",
                             arch="ARM64", runner=plan["macos_runner"], linux_profile="", linux_wrapper="",
                             cache_key="macos", rdp_unit_contracts=False, workers=1, build_id=build,
                             estimated_seconds=7200 if index < 2 else 3600,
                             capabilities=["display", "release", *caps],
                             selected_ids=[cid], case_digests={cid: "e" * 64}))
    return plan


class NativeBrowserPairTests(unittest.TestCase):
    def test_each_original_native_runner_can_handle_one_independent_browser_entry(self):
        plan = full_release()
        before = deepcopy(plan)
        pairs = pair_native_browser(plan, HEAD)
        self.assertEqual(plan, before)
        self.assertEqual(len(pairs), 4)
        restored = []
        for pair in pairs:
            verify_pair(plan, pair, HEAD, "23", "1")
            original = pair.copy()
            second = original.pop("followup")
            self.assertEqual((original["mode"], second["mode"]), ("native", "browser"))
            self.assertEqual((original["workers"], original["runner"]), (1, "macos-26"))
            if second["workers"] == 1:
                self.assertEqual(original["id"], "macos-native-shard-4")
                self.assertFalse(set(original["capabilities"]) & set(second["capabilities"]))
            restored.extend((original, second))
            wrong = deepcopy(pair)
            wrong["followup"]["workers"] = 3
            with self.assertRaises(ValueError):
                verify_pair(plan, wrong, HEAD, "23", "1")
        expected = [{k: e[k] for k in MATRIX_FIELDS} for e in plan["entries"]]
        self.assertCountEqual(restored, expected)

    def test_only_a_reviewed_full_release_layout_reuses_native_hosts(self):
        for patch in (dict(scope="selected"), dict(head="e"*40), dict(native_release=False),
                      dict(module_profile=True), dict(paired_selection=True), dict(macos_runner="macos-15-intel")):
            self.assertFalse(pair_native_browser(dict(full_release(), **patch), HEAD))
        for index, patch in [(0, dict(workers=3)), (4, dict(estimated_seconds=13000)),
                             (5, dict(arch="X64")), (5, dict(workers=2)), (5, dict(runner="macos-15")),
                             (6, dict(build_id="wrong")), (6, dict(group_id="wrong")),
                             (7, dict(selected_ids=[])), (7, dict(capabilities=["display", "release", "signed-mail", "vnc"]))]:
            with self.subTest(index=index, change=patch):
                plan = full_release()
                plan["entries"][index].update(patch)
                self.assertFalse(pair_native_browser(plan, HEAD))

    def test_both_ids_resolve_to_the_active_job_when_browser_fallback_is_skipped(self):
        plan = full_release()
        entries = {e["id"]: e for e in plan["entries"]}
        skipped = dict(name="execute-macos-browser", status="completed", conclusion="skipped")
        host = dict(name="macos-hosts / native-build-macos-arm64-release", status="completed", conclusion="success")
        for pair in pair_native_browser(plan, HEAD):
            a, b = pair["id"], pair["followup"]["id"]
            lane = "execute-macos-native" + ("-extra" if "signed-mail" in pair["capabilities"] else "")
            job = {"name": f"{lane} / {a} + {b}", "status": "in_progress"}
            self.assertEqual(blocked_entries(entries, [host, skipped]), set())
            self.assertEqual(blocked_entries(entries, [host, skipped, job]), set())
            job["status"] = "completed"
            self.assertEqual(blocked_entries(entries, [host, skipped, job]), {a, b})

    def test_attach_browsers_requires_the_original_matrices_or_falls_back_as_a_whole(self):
        plan = full_release()
        group = lanes(plan, "macos", "key")
        saved = deepcopy(group)
        self.assertTrue(attach_browsers(plan, HEAD, group))
        self.assertEqual(saved["shared"], group["shared"])
        self.assertEqual(saved["independent"], group["independent"])
        followups = []
        for phase in ("early", "extra"):
            for row, old in zip(group[phase], saved[phase], strict=True):
                followups.append(row.pop("followup")["id"])
                self.assertEqual(row, old)
        self.assertCountEqual(followups, [e["id"] for e in plan["entries"] if e["mode"] == "browser"])
        for field in ("runner", "capabilities", "id", "workers", "build_id"):
            changed = deepcopy(saved)
            changed["extra"][0][field] = None
            original = deepcopy(changed)
            with self.subTest(field=field):
                self.assertFalse(attach_browsers(plan, HEAD, changed))
                self.assertEqual(changed, original)
        for phase in ("early", "extra"):
            fewer = deepcopy(saved)
            fewer[phase].pop()
            self.assertFalse(attach_browsers(plan, HEAD, fewer))
        self.assertFalse(attach_browsers(plan, "0"*40, saved))

    def test_no_native_matrix_or_browser_receipt_can_disappear_after_pairing(self):
        for lane in ("execute-macos-native", "execute-macos-native-extra"):
            jobs = {"plan": {"result": "success", "outputs": {"macos_native_browser": "true"}},
                    "execute-macos-native": {"result": "success"}, "execute-macos-native-extra": {"result": "success"},
                    "execute-macos-browser": {"result": "skipped"}}
            for state in ("success", "skipped", "failure", None):
                if state is None:
                    jobs.pop(lane)
                else:
                    jobs[lane]["result"] = state
                with self.subTest(lane=lane, state=state), tempfile.TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                        os.environ, QA_JOB_RESULTS=json.dumps(jobs), GITHUB_STEP_SUMMARY="step.md",
                        QA_LINUX_OVERLAP_REQUIRED="false", QA_MACOS_BATCH_REQUIRED="false"):
                    path = Path("qa-ui-auto-report/ci-summary.json")
                    path.parent.mkdir()
                    path.write_text(json.dumps(dict(report_ok=True, passed=False, infrastructure_errors=[], failures=[])))
                    self.assertEqual(ci_job_results.main(), int(state != "success"))
                    self.assertIs(json.loads(path.read_bytes())["report_ok"], state == "success")

    def test_native_followup_uses_real_chromium_and_an_independent_checkout(self):
        entry = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-entry.yml").read_text())["jobs"]["entry"]
        action = "./.github/actions/qa-macos-browser-next"
        call = next(s for s in entry["steps"] if s.get("uses") == action)
        self.assertIn("matrix.mode == 'native'", call["if"])
        self.assertIn("matrix.followup.mode == 'browser'", call["if"])
        flow = yaml.safe_load((ROOT / action / "action.yml").read_text())["runs"]["steps"]
        runtime = next(s for s in flow if s.get("uses") == "./.github/actions/qa-runtime")
        self.assertEqual(runtime["with"]["mode"], "browser")
        self.assertIn("fromJSON(inputs.pair).mode == 'native'", runtime["if"])
        run = next(s for s in flow if "ci_execute.py" in s.get("run", ""))
        self.assertLess(flow.index(runtime), flow.index(run))
        self.assertEqual(run["env"]["QA_NATIVE_ARTIFACT"], "")
        self.assertTrue(any(s.get("uses") == "pnpm/action-setup@v4" for s in flow))


class BrowserPreviewTests(unittest.TestCase):
    def test_preview_wait_uses_this_invocations_artifact_and_the_selected_capabilities(self):
        plan = full_release()
        shard = plan["entries"][0]
        client = Mock(run_id="23")
        pause = Mock()
        item = dict(name="taoffice-pdf-browser-key", expired=False, workflow_run={"id": 23, "head_sha": HEAD},
                    digest="sha256:" + "8" * 64, size_in_bytes=10)
        job = dict(name="taoffice-pdf-browser-frontend / frontend", head_sha=HEAD,
                   run_attempt=1, status="in_progress", conclusion=None)
        client.listing.side_effect = [[dict(item, name=item["name"] + "x")],
                                      [dict(job, run_attempt=2, status="completed", conclusion="failure"), job],
                                      [item]]
        wait_previews(client, plan, shard, "key", sleep=pause)
        pause.assert_called_once()
        client.listing.side_effect = [[], [dict(job, status="completed", conclusion="failure")]]
        with self.assertRaisesRegex(ValueError, "taoffice-pdf.*failure"):
            wait_previews(client, plan, shard, "key", sleep=pause)
        for bad in [dict(item, workflow_run={"id": 23, "head_sha": "3"*40}), dict(item, digest=None)]:
            client.listing.side_effect = [[bad]]
            with self.assertRaises(ValueError):
                wait_previews(client, plan, shard, "key", sleep=pause)
        client.listing.side_effect = [[], [job]]
        with self.assertRaises(TimeoutError):
            wait_previews(client, plan, shard, "key", sleep=pause, timeout=1, clock=iter([0,0,2]).__next__)
        idle = Mock(run_id="23")
        wait_previews(idle, plan, plan["entries"][3], "key")
        wait_previews(idle, plan, dict(capabilities=["taoffice-video", "taoffice-project"]), "key")
        idle.listing.assert_not_called()

    def test_native_browser_preview_readiness_and_diagnostic_boundaries(self):
        flow = yaml.safe_load((ROOT / ".github/actions/qa-macos-browser-next/action.yml").read_text())["runs"]["steps"]
        check = next(s for s in flow if "qa_ui_auto.ci_macos_browser" in s.get("run", ""))
        install = next(s for s in flow if s.get("uses") == "./.github/actions/qa-browser-previews")
        stage = next(s for s in flow if "stage_screenshot_artifacts.py" in s.get("run", ""))
        self.assertLess(flow.index(check), flow.index(install))
        self.assertEqual(check["env"]["QA_ARTIFACT_KEY"], "${{ inputs.artifact_key }}")
        self.assertEqual(check["env"]["GH_TOKEN"], "${{ github.token }}")
        self.assertNotIn("continue-on-error", check)
        self.assertNotIn("--macos-crash-reports", stage["run"])
        self.assertIn("--source", stage["run"])
        self.assertIn("--report", stage["run"])
        action = yaml.safe_load((ROOT / ".github/actions/qa-browser-previews/action.yml").read_text())["runs"]
        names = {s["with"]["name"].split("-browser-")[0] for s in action["steps"]
                 if s.get("uses") == "./.github/actions/qa-download-artifact"}
        self.assertEqual(names, HOSTED_PREVIEWS)


class BrowserPairsTests(unittest.TestCase):
    def test_two_allocations_retain_all_four_shards_including_serial_services(self):
        plan = example()
        original = deepcopy(plan)
        pairs = pair_browser(plan, HEAD)
        self.assertEqual(len(pairs), 2)
        self.assertEqual(plan, original)
        jobs = []
        for pair in pairs:
            verify_pair(plan, pair, HEAD, "23", "1")
            first = pair.copy()
            second = first.pop("followup")
            self.assertEqual(first["workers"], 2)
            self.assertNotIn("vnc", first["capabilities"])
            jobs.extend([first, second])
        rows = [{k: e[k] for k in MATRIX_FIELDS} for e in plan["entries"]]
        self.assertCountEqual(rows, jobs)
        self.assertTrue(any(p["followup"]["workers"] == 1 and "vnc" in p["followup"]["capabilities"]
                            for p in pairs))

    def test_unsupported_requests_keep_original_matrix(self):
        for key, value in [("scope", "selected"), ("scope", "smoke"), ("head", "a"*40),
                           ("macos_runner", "macos-15-intel"), ("entries", example()["entries"][:3])]:
            with self.subTest(key=key):
                self.assertFalse(pair_browser({**example(), key: value}, HEAD))
        for index, change in [(0, dict(arch="X64")), (2, dict(capabilities=["updater"])),
                              (0, dict(estimated_seconds=20000)), (0, dict(runner="macos-15")),
                              (3, dict(workers=2)), (3, dict(id="macos-browser-shard-1"))]:
            plan = example()
            plan["entries"][index].update(change)
            with self.subTest(change=change):
                self.assertFalse(pair_browser(plan, HEAD))

    def test_reject_modified_matrix_and_foreign_or_stale_selection(self):
        plan = example()
        pairs = pair_browser(plan, HEAD)
        for key, change in [("id", "native"), ("workers", 4), ("runner", "macos-15"),
                            ("capabilities", []), ("mode", "native")]:
            job = deepcopy(pairs[0])
            job["followup"][key] = change
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_pair(plan, job, HEAD, "23", "1")
        for head, run, attempt in ((HEAD, "23", "2"), (HEAD, "24", "1"), ("b" * 40, "23", "1")):
            with self.assertRaises(ValueError):
                verify_pair(plan, pairs[0], head, run, attempt)

    def test_live_monitor_matches_both_slots_without_marking_other_shards(self):
        plan = example()
        entries = {e["id"]: e for e in plan["entries"]}
        row = pair_browser(plan, HEAD)[0]
        a, b = row["id"], row["followup"]["id"]
        job = {"name": f"execute-macos-browser / {a} + {b}", "status": "in_progress"}
        self.assertFalse(blocked_entries(entries, [job]))
        job["status"] = "completed"
        self.assertEqual(blocked_entries(entries, [job]), {a, b})

    def test_followup_has_an_isolated_checkout_setup_process_and_upload(self):
        def load(name):
            return yaml.safe_load((ROOT / ".github" / name).read_text())
        main = load("workflows/qa-ui-auto-platforms.yml")["jobs"]
        entry = load("workflows/qa-ui-auto-entry.yml")["jobs"]["entry"]
        self.assertIn("macos_browser_pairs", main["plan"]["outputs"]["macos_browser_matrix"])
        self.assertIn("test_ci_macos_browser", str(main["tool-contracts"]))
        self.assertIn("matrix.followup.id", entry["name"])
        steps = entry["steps"]
        second = next(s for s in steps if s.get("uses") == "./.github/actions/qa-macos-browser-next")
        archive = next(s for s in steps if s.get("with", {}).get("name") == "qa-${{ matrix.id }}-${{ inputs.artifact_key }}")
        self.assertLess(steps.index(archive), steps.index(second))
        for clause in ("!cancelled()", "matrix.followup.id", "runner.os == 'macOS'", "matrix.mode == 'browser'"):
            self.assertIn(clause, second["if"])
        self.assertNotIn("continue-on-error", second)
        self.assertEqual(second["with"]["pair"], "${{ toJSON(matrix) }}")
        followup = load("actions/qa-macos-browser-next/action.yml")["runs"]["steps"]
        self.assertFalse(any(s.get("continue-on-error") for s in followup))
        self.assertEqual(followup[0]["uses"], "actions/checkout@v4")
        self.assertFalse(followup[0]["with"]["persist-credentials"])
        path = followup[0]["with"]["path"]
        self.assertTrue(path and path != ".")
        self.assertEqual(followup[0]["with"]["ref"], "${{ inputs.head }}")
        self.assertTrue(any("qa-selection-" in s.get("with", {}).get("name", "") for s in followup))
        setup = next(s for s in followup if "ci_services.py install" in s.get("run", ""))
        self.assertIn("followup.capabilities", setup["env"]["QA_CAPABILITIES"])
        self.assertTrue(any("test_browser_case" in s.get("run", "") for s in followup))
        previews = "./.github/actions/qa-browser-previews"
        self.assertTrue(any(s.get("uses") == previews for s in steps))
        self.assertTrue(any(s.get("uses") == previews for s in followup))
        commands = [s["run"] for s in followup if "run" in s]
        positions = [next(i for i, cmd in enumerate(commands) if key in cmd)
                     for key in ("qa_ui_auto.ci_macos_browser", "pnpm install --frozen-lockfile",
                                 "ci_services.py install", "ci_execute.py", "stage_screenshot_artifacts.py")]
        self.assertEqual(positions, sorted(positions))
        self.assertTrue(all(s["working-directory"] == path for s in followup if "run" in s))
        self.assertEqual(followup[-1]["uses"], "actions/upload-artifact@v4")
        self.assertIn("always()", followup[-1]["if"])
        self.assertEqual(followup[-1]["with"]["if-no-files-found"], "error")
        self.assertTrue(followup[-1]["with"]["include-hidden-files"])
        self.assertIn("followup.id", followup[-1]["with"]["name"])
        self.assertIn(path + "/qa-ui-auto-report/", followup[-1]["with"]["path"])
        self.assertNotIn("secrets.", json.dumps(followup))
