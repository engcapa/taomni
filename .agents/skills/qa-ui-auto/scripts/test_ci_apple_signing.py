"""Batch ARM64 signers only after validating every original selection and producer."""
from contextlib import chdir
from copy import deepcopy
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import yaml

from qa_ui_auto import ci_apple_signing, ci_job_results
from qa_ui_auto.ci_lanes import APPLE_HOSTS, apple_recipes, lanes, macos_batch
from test_ci_macos_exports import HEAD, KEY, example

ROOT = Path(__file__).resolve().parents[4]


def read(path):
    return yaml.safe_load((ROOT / path).read_text())


def fixture():
    plan = example()
    signed = ["signed-calculator", "signed-local-rdp", "signed-taoffice-video", "signed-taoffice-excel"]
    for e in plan["entries"][-2:]:
        e["capabilities"].extend(signed)
    plan["entries"][-1]["capabilities"].append("signed-local-rdp-lifecycle")
    plan["builds"][0]["capabilities"] = sorted({c for e in plan["entries"] if e["mode"] == "native"
                                               for c in e["capabilities"]})
    hosts = macos_batch(plan, KEY, HEAD)
    rows = lanes(plan, "macos", KEY)["shared"]
    matrix = {"include": [dict(row, staged=row["module"] in hosts) for row in rows]}
    args = dict(sha=HEAD, workflow=HEAD, run="23", attempt="1", key=KEY, runner=plan["macos_runner"],
                matrix=matrix, builds={"include": deepcopy(plan["builds"])})
    return plan, args


class AppleAdmissionTests(unittest.TestCase):
    def test_exact_allocation_set_matches_the_original_host_and_lifecycle(self):
        plan, args = fixture()
        original = deepcopy(plan)
        recipes = ci_apple_signing.admission(plan, **args)
        self.assertEqual(plan, original)
        self.assertEqual(set(recipes), APPLE_HOSTS)
        self.assertEqual([k for k, r in recipes.items() if r["lifecycle"]], ["rdp-server"])
        for name, data in recipes.items():
            self.assertEqual(data["platform"], "darwin-aarch64")
            self.assertEqual(data["target"], "aarch64-apple-darwin")
            self.assertEqual(data["key"], KEY + "-" + name)
            self.assertEqual(data["host_package"], "taomni-plugin-" + name)
            self.assertFalse(data["legacy_roster"])
        rows = args["matrix"]["include"]
        for name in APPLE_HOSTS:
            self.assertFalse(apple_recipes([row for row in rows if row["module"] != name], recipes))
        extra = dict(rows[0], apple=True, module="extra")
        self.assertFalse(apple_recipes(rows + [extra], recipes))
        for field, bad in [("key", "wrong"), ("legacy_roster", True), ("target", "x86_64-apple-darwin"),
                           ("platform", "darwin-x86_64"), ("host_package", "taomni-plugin-mail")]:
            changed = deepcopy(recipes)
            changed["calculator"][field] = bad
            self.assertFalse(apple_recipes(rows, changed))

    def test_no_cross_target_deleted_inserted_or_stale_approval(self):
        plan, args = fixture()
        for invalid in [dict(sha="a"*40), dict(workflow="0"*40), dict(run="24"), dict(attempt="3"),
                        dict(runner="macos-15"), dict(runner="macos-15-intel"), dict(key="d"*31),
                        dict(builds={"include": []}), dict(matrix={"include": []})]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                ci_apple_signing.admission(plan, **{**args, **invalid})
        for field, bad in [("module", "unreviewed"), ("key", "3"*32), ("staged", False),
                           ("caller", "signed-mail-macos"), ("apple", False)]:
            edited = deepcopy(args)
            target = next(row for row in edited["matrix"]["include"] if row["module"] == "calculator")
            target[field] = bad
            with self.subTest(field=field), self.assertRaises(ValueError):
                ci_apple_signing.admission(plan, **edited)
        for invalid in (dict(scope="selected"), dict(head="0"*40), dict(paired_selection=True),
                        dict(native_release=False), dict(module_profile="full")):
            with self.assertRaises(ValueError):
                ci_apple_signing.admission({**plan, **invalid}, **args)

    def test_emitted_recipes_are_rebuilt_by_the_workflow_checkout_on_native_arm64(self):
        plan, args = fixture()
        env = dict(GITHUB_SHA=HEAD, GITHUB_RUN_ID="23", GITHUB_RUN_ATTEMPT="1", QA_WORKFLOW_SHA=HEAD,
                   QA_SIGNING_RUNNER="macos-26", QA_ARTIFACT_KEY=KEY, GITHUB_OUTPUT="out",
                   QA_SHARED_MATRIX=json.dumps(args["matrix"]), QA_NATIVE_BUILDS=json.dumps(args["builds"]))
        with TemporaryDirectory() as directory, chdir(directory), patch.dict(os.environ, env), \
                patch.object(ci_apple_signing.platform, "system", return_value="Darwin"), \
                patch.object(ci_apple_signing.platform, "machine", return_value="arm64") as cpu, \
                patch.object(ci_apple_signing.subprocess, "check_output", return_value=HEAD) as checkout:
            path = Path("qa-ui-auto-report/selection.json")
            path.parent.mkdir()
            path.write_text(json.dumps(plan))
            ci_apple_signing.main()
            rows = dict(line.split("=", 1) for line in Path("out").read_text().splitlines())
            self.assertEqual(rows.pop("modules").split(), sorted(APPLE_HOSTS))
            self.assertEqual(rows.pop("lifecycle"), "rdp-server")
            self.assertEqual({k: json.loads(v) for k, v in rows.items()}, ci_apple_signing.admission(plan, **args))
            checkout.return_value = "b"*40
            with self.assertRaises(ValueError):
                ci_apple_signing.main()
            checkout.return_value = HEAD
            cpu.return_value = "x86_64"
            with self.assertRaises(ValueError):
                ci_apple_signing.main()

    def test_staged_apple_source_cannot_defer_a_different_module_or_workflow_revision(self):
        job = read(".github/workflows/qa-modular-packages.yml")["jobs"]["source"]
        step = next(s for s in job["steps"] if s.get("id") == "macos_runner")
        guard = step["run"].split("\n", 1)[1].rsplit("\nPY", 1)[0]
        _, args = fixture()
        env = dict(PACKAGE_DEFER_APPLE="true", PACKAGE_SIGN_APPLE="true", PACKAGE_STAGED_MACOS_HOST="true",
                   GITHUB_SHA=HEAD, PACKAGE_SOURCE=HEAD, PACKAGE_WORKFLOW_SHA=HEAD, PACKAGE_ARTIFACT_KEY=KEY,
                   PACKAGE_MACOS_RUNNER="macos-26", PACKAGE_NATIVE_BUILDS=json.dumps(args["builds"]),
                   QA_MODULE="calculator", GITHUB_OUTPUT="out")
        with TemporaryDirectory() as directory, chdir(directory), patch.dict(os.environ, env):
            exec(compile(guard, "host-selection", "exec"), {})
            self.assertIn("darwin-aarch64", Path("out").read_text())
            for changes in (dict(PACKAGE_SIGN_APPLE="false"), dict(PACKAGE_STAGED_MACOS_HOST="false"),
                            dict(PACKAGE_SOURCE="b"*40), dict(PACKAGE_WORKFLOW_SHA="a"*40),
                            dict(QA_MODULE="mail"), dict(PACKAGE_MACOS_RUNNER="macos-15-intel")):
                with patch.dict(os.environ, changes), self.assertRaises(SystemExit):
                    exec(compile(guard, "host-selection", "exec"), {})

    def test_summary_requires_all_apple_outputs_and_successful_jobs(self):
        for expect, present, state in [(True, True, "success"), (True, False, "success"),
                                       (True, True, "cancelled"), (False, False, "success")]:
            data = {"plan": dict(result="success", outputs=dict(macos_apple_batch=str(expect).lower())),
                    "packages-macos-shared": dict(result=state, outputs=dict(apple_signed=str(present).lower()))}
            with TemporaryDirectory() as directory, chdir(directory), patch.dict(
                    os.environ, QA_JOB_RESULTS=json.dumps(data), GITHUB_STEP_SUMMARY="step.md",
                    QA_MACOS_BATCH_REQUIRED="false", QA_LINUX_OVERLAP_REQUIRED="false"):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False, failures=[], infrastructure_errors=[])))
                complete = state == "success" and (not expect or present)
                self.assertEqual(ci_job_results.main(), int(not complete))
                summary = json.loads(path.read_bytes())
                self.assertIs(summary["report_ok"], complete)
                self.assertIs(summary["passed"], False)
                if not complete:
                    self.assertEqual(summary["infrastructure_errors"][0]["entry"], "packages-macos-shared")


class AppleSigningWorkflowTests(unittest.TestCase):
    def setUp(self):
        self.group = read(".github/workflows/qa-macos-packages.yml")
        self.signer = self.group["jobs"]["apple"]
        self.steps = self.signer["steps"]
        self.modules = read(".github/workflows/qa-modular-packages.yml")
        self.root = read(".github/workflows/qa-ui-auto-platforms.yml")["jobs"]

    def test_only_the_full_shared_call_can_replace_apple_jobs(self):
        self.assertIn("test_ci_apple_signing", str(self.root["tool-contracts"]))
        self.assertEqual(self.root["plan"]["outputs"]["macos_apple_batch"],
                         "${{ steps.lanes.outputs.macos_apple_batch }}")
        self.assertEqual(self.root["packages-macos-shared"]["with"]["apple_batch"],
                         "${{ needs.plan.outputs.macos_apple_batch == 'true' }}")
        self.assertNotIn("apple_batch", self.root["packages-macos-independent"]["with"])
        option = self.group[True]["workflow_call"]["inputs"]["apple_batch"]
        self.assertIs(option["default"], False)
        self.assertNotIn("workflow_dispatch", self.group[True])
        caller = self.group["jobs"]["packages"]
        self.assertEqual(caller["uses"], "./.github/workflows/qa-modular-packages.yml")
        self.assertEqual(caller["with"]["defer_apple_signing"], "${{ inputs.apple_batch && matrix.apple }}")
        self.assertEqual(caller["with"]["artifact_key"], "${{ matrix.key }}")
        self.assertEqual(caller["with"]["head"], "${{ inputs.head }}")
        self.assertEqual(caller["with"]["module"], "${{ matrix.module }}")
        for secret in ("TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"):
            self.assertIn("!(inputs.apple_batch && matrix.apple)", caller["secrets"][secret])
        self.assertNotIn("defer_apple_signing", self.modules[True]["workflow_dispatch"]["inputs"])
        self.assertIs(self.modules[True]["workflow_call"]["inputs"]["defer_apple_signing"]["default"], False)
        self.assertIn("!inputs.defer_apple_signing", self.modules["jobs"]["sign"]["if"])
        for job in ("source", "desktop-frontend", "build"):
            self.assertNotIn("defer_apple_signing", self.modules["jobs"][job].get("if", ""))
        for key in ("inputs.apple_batch", "needs.packages.result == 'success'", "workflow_dispatch",
                    "engcapa/taomni", "refs/heads/", "inputs.head == github.sha",
                    "inputs.head == github.workflow_sha", "qa-ui-auto-platforms.yml@",
                    "inputs.macos_runner == 'macos-15'", "inputs.macos_runner == 'macos-26'"):
            self.assertIn(key, self.signer["if"])
        self.assertEqual(self.signer["needs"], ["hosts", "packages"])
        self.assertIn("inputs.host_matrix == '' || needs.hosts.result == 'success'", self.signer["if"])
        self.assertNotIn("strategy", self.signer)
        self.assertNotIn("continue-on-error", self.signer)
        self.assertEqual(self.signer["runs-on"],
                         "${{ inputs.macos_runner == 'macos-26' && 'macos-26' || 'macos-15' }}")

    def test_no_candidate_checkout_or_cache_and_no_secrets_before_every_payload_is_verified(self):
        checkout, = [s for s in self.steps if "checkout@" in s.get("uses", "")]
        self.assertEqual(checkout["with"], {"ref": "${{ github.workflow_sha }}", "persist-credentials": False})
        self.assertFalse(any("cache" in s.get("uses", "").lower() for s in self.steps))
        self.assertNotIn("secrets.", str(self.signer["env"]))
        self.assertNotIn("continue-on-error", json.dumps(self.steps))
        compile_step = next(s for s in self.steps if s.get("name", "").startswith("Compile trusted"))
        single = self.modules["jobs"]["sign"]["steps"]
        self.assertEqual(compile_step, next(s for s in single if s.get("name", "").startswith("Compile trusted")))
        approve = next(s for s in self.steps if s.get("id") == "approved")
        self.assertEqual(approve["run"], "python -m qa_ui_auto.ci_apple_signing")
        self.assertEqual(approve["env"]["QA_WORKFLOW_SHA"], "${{ github.workflow_sha }}")
        self.assertLess(self.steps.index(compile_step), self.steps.index(approve))
        imports, business = [s for s in self.steps if "secrets." in json.dumps(s)]
        self.assertEqual(imports["run"], "node scripts/configure-release-signing.mjs")
        self.assertEqual(imports["env"], next(s["env"] for s in single if s.get("name") == imports["name"]))
        self.assertEqual(business["env"]["TAURI_SIGNING_PRIVATE_KEY"], "${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}")
        host = next(s for s in self.steps if "qa-sign-host.sh" in s.get("run", ""))
        cleanup = next(s for s in self.steps if "--cleanup-macos" in s.get("run", ""))
        self.assertIn("always()", cleanup["if"])
        self.assertLess(self.steps.index(imports), self.steps.index(host))
        self.assertLess(self.steps.index(host), self.steps.index(cleanup))
        self.assertLess(self.steps.index(cleanup), self.steps.index(business))
        for step, script in [(host, "qa-sign-host.sh"), (business, "qa-sign-business.sh")]:
            self.assertIn("for slug in $MODULES", step["run"])
            self.assertIn("bash .github/scripts/" + script, step["run"])
            self.assertIn('"qa-apple/$slug"', step["run"])
            self.assertIn("MODULE_LIFECYCLE", step["run"])
            self.assertEqual(step["env"]["MODULES"], "${{ steps.approved.outputs.modules }}")
            self.assertEqual(step["env"]["LIFECYCLE"], "${{ steps.approved.outputs.lifecycle }}")
            self.assertNotIn("secrets.", step["run"])
            self.assertNotIn("cargo", step["run"])
            self.assertTrue(any(s.get("run") == "bash .github/scripts/" + script for s in single))
        for action, phase in (("qa-stage-apple", "stage"), ("qa-upload-apple", "upload")):
            steps = [s for s in self.steps if s.get("uses") == "./.github/actions/" + action]
            self.assertCountEqual([s["with"]["module"] for s in steps], APPLE_HOSTS)
            for step in steps:
                slug = step["with"]["module"]
                self.assertEqual(step["with"]["recipe"], "${{ steps.approved.outputs." + slug + " }}")
                self.assertNotIn("if", step)
                if phase == "stage":
                    self.assertLess(self.steps.index(approve), self.steps.index(step))
                    self.assertLess(self.steps.index(step), self.steps.index(imports))
                else:
                    self.assertLess(self.steps.index(business), self.steps.index(step))
                    self.assertIn("steps.upload-" + slug + ".outcome == 'success'", self.signer["outputs"]["apple_signed"])
        self.assertEqual(self.group[True]["workflow_call"]["outputs"]["apple_signed"]["value"],
                         "${{ jobs.apple.outputs.apple_signed }}")

    def test_stage_and_publishing_actions_use_original_artifact_names_and_strict_checks(self):
        stage = read(".github/actions/qa-stage-apple/action.yml")["runs"]["steps"]
        upload = read(".github/actions/qa-upload-apple/action.yml")["runs"]["steps"]
        self.assertNotIn("secrets.", json.dumps(stage + upload))
        self.assertNotIn("continue-on-error", json.dumps(stage + upload))
        self.assertNotIn("cache@", json.dumps(stage + upload))
        self.assertIn("unsigned-module-darwin-aarch64-", stage[0]["with"]["name"])
        self.assertIn("ci_macos_packages check", stage[1]["run"])
        self.assertIn("qa_verify_module.py", stage[1]["run"])
        self.assertIn("frontend-", stage[2]["with"]["name"])
        self.assertIn("stage-vnc-frontend.py", stage[3]["run"])
        self.assertIn("unsigned-previous handshake-failure", stage[3]["run"])
        self.assertEqual(stage[3]["env"]["FRONTEND_TOOLING"], "${{ github.workflow_sha }}")
        self.assertEqual(stage[3]["env"]["MODULE_SOURCE"], "${{ github.sha }}")
        for step, prefix in zip(upload[:2], ("qa-modular-package", "qa-module-macos-signature"), strict=True):
            self.assertEqual(step["uses"], "actions/upload-artifact@v4")
            self.assertEqual(step["with"]["name"], prefix + "-darwin-aarch64-${{ fromJSON(inputs.recipe).key }}")
            self.assertEqual(step["with"]["if-no-files-found"], "error")
            self.assertIn("qa-apple/${{ inputs.module }}/", step["with"]["path"])
        self.assertIn("artifact-digest", str(upload[-1]["env"]))
        self.assertIn("artifact-id", str(upload[-1]["env"]))
