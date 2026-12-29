"""Full macOS browser waves must still execute every original shard exactly once."""
from copy import deepcopy
import json
from pathlib import Path
import unittest

import yaml

from ci_live_shards import blocked_entries
from qa_ui_auto.ci_macos_browser import pair_browser, verify_pair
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
