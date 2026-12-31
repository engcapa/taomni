"""Contracts for the ARM64 module producer and its isolated signers."""
import json
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import yaml

from qa_ui_auto import ci_job_results
from qa_ui_auto.ci_lanes import MODULES, macos_batch, producers
from qa_ui_auto.ci_macos_packages import verify_host, verify_plan

ROOT = Path(__file__).resolve().parents[4]
WORKFLOWS = ROOT / ".github/workflows"
HEAD = "f" * 40
KEY = "3" * 32


def plan():
    capabilities = list(MODULES) + ["signed-roster", "signed-mfa-lifecycle"]
    return dict(scope="all", head=HEAD, macos_runner="macos-26",
                builds=[dict(platform_key="macos", arch="ARM64", runner="macos-26",
                             capabilities=capabilities)])


class MacOSPackageTests(unittest.TestCase):
    def test_linux_build_dependencies_are_limited_to_the_linux_rdp_target(self):
        jobs = yaml.safe_load((WORKFLOWS / "qa-modular-packages.yml").read_text())["jobs"]
        install = next(s for s in jobs["build"]["steps"]
                       if "install-release-pipewire.sh" in s.get("run", ""))
        self.assertIn("env.QA_MODULE == 'rdp-server'", install["if"])
        self.assertIn("runner.os == 'Linux'", install["if"])
        self.assertIn("matrix.platform == 'linux-x86_64'", install["if"])
        self.assertNotIn("continue-on-error", install)

    def test_each_selected_host_has_one_immutable_target_and_the_original_artifact_key(self):
        p = plan()
        selected = macos_batch(p, KEY, HEAD)
        expected = producers(p["builds"], "macos", KEY, False)
        for cap, row in expected.items():
            slug = row["module"]
            manifest = json.loads((ROOT / "src-tauri/plugins" / slug / "module.json").read_bytes())
            if host := manifest["entry"].get("host"):
                recipe = selected[slug]
                self.assertEqual(recipe["host_package"], host)
                self.assertEqual(recipe["target"], "aarch64-apple-darwin")
                self.assertEqual(recipe["platform"], "darwin-aarch64")
                self.assertEqual(recipe["key"], row["key"])
                self.assertEqual(recipe["legacy_roster"], cap == "signed-module")
                self.assertEqual(recipe["lifecycle"], cap in {"signed-module", "signed-mfa"})
            else:
                self.assertNotIn(slug, selected)
        self.assertEqual(len(selected), 15)
        self.assertFalse(macos_batch(dict(p, builds=p["builds"] * 2), KEY, HEAD))
        self.assertEqual(producers(p["builds"] * 2, "macos", KEY, False), expected)

    def test_explicit_selection_cross_revision_and_other_platforms_keep_their_own_builder(self):
        p = plan()
        self.assertFalse(macos_batch(p, KEY, "1" * 40))
        self.assertFalse(macos_batch(dict(p, scope="selected"), KEY, HEAD))
        self.assertFalse(macos_batch(dict(p, macos_runner="macos-15-intel"), KEY, HEAD))
        p["builds"][0].update(platform_key="linux", arch="X64", runner="ubuntu-22.04")
        self.assertFalse(macos_batch(p, KEY, HEAD))

    def test_no_unselected_host_or_lifecycle_build_can_be_added(self):
        p = plan()
        p["builds"][0]["capabilities"] = ["signed-mail", "signed-local-rdp", "signed-taoffice-pdf"]
        batch = macos_batch(p, KEY, HEAD)
        self.assertEqual(set(batch), {"mail", "rdp-server"})
        self.assertFalse(any(row["legacy_roster"] or row["lifecycle"] for row in batch.values()))
        p["builds"][0]["arch"] = "X64"
        with self.assertRaisesRegex(ValueError, "ARM64"):
            macos_batch(p, KEY, HEAD)

    def test_attempt_target_selection_and_invocation_key_cannot_drift(self):
        p = dict(plan(), run_id="123", attempt="1")
        recipes = macos_batch(p, KEY, HEAD)
        expected = dict(sha=HEAD, key=KEY, run="123", attempt="1", runner="macos-26")
        verify_plan(p, recipes, **expected)
        for field, bad in dict(run="456", attempt="2", sha="a"*40, key="other", runner="macos-15").items():
            with self.subTest(field=field), self.assertRaises(ValueError):
                verify_plan(p, recipes, **{**expected, field: bad})
        recipes["mfa"]["lifecycle"] = False
        with self.assertRaisesRegex(ValueError, "recipes"):
            verify_plan(p, recipes, **expected)

    def test_missing_wrong_source_and_wrong_architecture_fail_before_signing(self):
        recipe = macos_batch(plan(), KEY, HEAD)["mfa"]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stamp = dict(module="mfa", platform="darwin-aarch64", sourceSha=HEAD)
            (root / "candidate-source.json").write_text(json.dumps(stamp))
            manifest = json.loads((ROOT / "src-tauri/plugins/mfa/module.json").read_bytes())
            for name in ("unsigned-module", "unsigned-previous"):
                dest = root / name
                dest.mkdir()
                if name == "unsigned-previous":
                    manifest["version"] += "-qa.previous"
                (dest / "module.json").write_text(json.dumps(manifest))
                binary = dest / manifest["entry"]["host"]
                binary.write_bytes(struct.pack("<IIII16x", 0xFEEDFACF, 0x0100000C, 0, 2) + name.encode())
            verify_host(root, "mfa", HEAD, recipe)
            binary.write_bytes((root / "unsigned-module" / binary.name).read_bytes())
            with self.assertRaisesRegex(ValueError, "independently compiled"):
                verify_host(root, "mfa", HEAD, recipe)
            with self.assertRaisesRegex(ValueError, "variant"):
                verify_host(root, "mfa", HEAD, dict(recipe, lifecycle=False))
            with self.assertRaisesRegex(ValueError, "source"):
                verify_host(root, "mfa", "e"*40, recipe)
            for data in [b"", struct.pack("<IIII16x", 0xFEEDFACF, 0x01000007, 0, 2)]:
                binary.write_bytes(data)
                with self.assertRaisesRegex(ValueError, "ARM64"):
                    verify_host(root, "mfa", HEAD, recipe)
            binary.unlink()
            with self.assertRaisesRegex(ValueError, "missing"):
                verify_host(root, "mfa", HEAD, recipe)

    def test_one_unprivileged_worker_publishes_all_selected_host_archives_individually(self):
        def jobs(filename):
            return yaml.safe_load((WORKFLOWS / filename).read_text())["jobs"]
        main = jobs("qa-ui-auto-platforms.yml")
        combined = main["macos-hosts"]
        entry = jobs("qa-ui-auto-entry.yml")["entry"]
        batch = yaml.safe_load((ROOT / ".github/actions/qa-macos-hosts/action.yml").read_text())["runs"]
        official = jobs("qa-modular-packages.yml")
        self.assertIn("macos-hosts", main["summarize"]["needs"])
        self.assertNotIn("secrets", combined)
        self.assertEqual(combined["uses"], "./.github/workflows/qa-ui-auto-entry.yml")
        self.assertEqual(combined["with"], {
            **main["build-macos"]["with"],
            "matrix": "${{ needs.plan.outputs.macos_host_matrix || needs.plan.outputs.macos_build_matrix }}",
            "operation": "${{ needs.plan.outputs.macos_host_matrix != '' && 'run' || 'build' }}",
            "inline_macos_build": "${{ needs.plan.outputs.macos_host_matrix != '' }}",
            "workspace_stage_trace": "${{ inputs.workspace_stage_trace || false }}",
            "macos_hosts": "${{ needs.plan.outputs.macos_batch }}",
        })
        self.assertIn("needs.plan.outputs.macos_batch != ''", combined["if"])
        self.assertIn("needs.plan.outputs.macos_batch == ''", main["build-macos"]["if"])
        self.assertEqual(entry["runs-on"], "${{ matrix.runner }}")
        steps = entry["steps"]
        runtime = next(s for s in steps if s.get("name") == "Upload native runtime once per build")
        compile_hosts = next(s for s in steps if s.get("uses") == "./.github/actions/qa-macos-hosts")
        self.assertLess(steps.index(runtime), steps.index(compile_hosts))
        self.assertTrue(runtime["id"])
        self.assertIn("inputs.macos_hosts != ''", compile_hosts["if"])
        self.assertNotIn("continue-on-error", compile_hosts)
        self.assertIn("qa-arm64-hosts", compile_hosts["env"]["CARGO_TARGET_DIR"])
        self.assertIn("qa-arm64-hosts", next(s for s in batch["steps"]
                                            if s.get("uses") == "Swatinem/rust-cache@v2")["with"]["workspaces"])
        self.assertNotIn("secrets.", json.dumps(batch))
        self.assertEqual(compile_hosts["with"]["runner"], "${{ matrix.runner }}")
        self.assertEqual(compile_hosts["with"]["hosts"], "${{ inputs.macos_hosts }}")
        self.assertEqual(entry["outputs"]["runtime_ready"], "${{ steps.runtime-upload.outcome == 'success' }}")
        self.assertEqual(entry["outputs"]["hosts_built"], "${{ steps.macos-hosts.outcome == 'success' }}")
        self.assertEqual(compile_hosts["id"], "macos-hosts")
        self.assertEqual(runtime["id"], "runtime-upload")
        for action in batch["steps"]:
            if "run" in action:
                self.assertEqual(action["shell"], "bash")
        for phase in ("execute-macos-native", "execute-macos-native-extra"):
            self.assertIn("macos-exports", main[phase]["needs"])
            self.assertIn("needs.macos-exports.outputs.runtime_ready == 'true'", main[phase]["if"])
        action = "./.github/actions/qa-unsigned-module"
        build_steps = [s for s in batch["steps"] if s.get("uses") == action]
        self.assertCountEqual([step["env"]["QA_MODULE"] for step in build_steps],
                              list(macos_batch(plan(), KEY, HEAD)))
        for step in build_steps:
            slug = step["env"]["QA_MODULE"]
            for expr in ("target", "host_package", "artifact_key"):
                self.assertIn(f"['{slug}']", step["with"][expr])
            self.assertIn("steps.admission.outcome == 'success'", step["if"])
            self.assertIn(f"['{slug}']", step["if"])
            self.assertNotIn("continue-on-error", step)
        single = official["build"]["steps"]
        self.assertTrue(any(s.get("uses") == action for s in single))
        download = next(s for s in single if s.get("uses") == "./.github/actions/qa-download-artifact")
        self.assertEqual(download["if"], "inputs.staged_macos_host")
        self.assertIn("unsigned-module-${{ matrix.platform }}-", download["with"]["name"])
        self.assertIn("needs.build.result == 'success'", official["sign"]["if"])
        recipe = yaml.safe_load((ROOT / action / "action.yml").read_text())
        self.assertNotIn("secrets.", json.dumps(recipe))
        steps = recipe["runs"]["steps"]
        for name in ("Stage the platform payload", "Compile the previous host version for the native lifecycle test"):
            self.assertIn("CARGO_TARGET_DIR", next(s for s in steps if s.get("name") == name)["run"])
        uploads = [i for i, s in enumerate(steps) if s.get("uses") == "actions/upload-artifact@v4"]
        self.assertEqual(len(uploads), 1)
        self.assertEqual(steps[uploads[0]]["with"]["if-no-files-found"], "error")
        self.assertIn("verify", steps[uploads[0]-1]["name"].lower())
        self.assertIn("always()", steps[uploads[0]+1]["if"])

    def test_runtime_guard_contracts_must_finish_before_the_shared_upload(self):
        workflow = yaml.safe_load((WORKFLOWS / "qa-ui-auto-entry.yml").read_text())
        entry = workflow["jobs"]["entry"]
        guard = "./.github/actions/qa-runtime-guards"
        steps = entry["steps"]
        check = next(s for s in steps if s.get("uses") == guard)
        build = next(s for s in steps if s.get("name") == "Build and export the verified native runtime")
        publish = next(s for s in steps if s.get("id") == "runtime-upload")
        self.assertLess(steps.index(build), steps.index(check))
        self.assertLess(steps.index(check), steps.index(publish))
        self.assertEqual(check["if"], "env.QA_DO_BUILD == 'true' && runner.os != 'Linux'")
        self.assertNotIn("continue-on-error", check)
        self.assertNotIn("continue-on-error", publish)
        self.assertEqual(check["with"]["profile"], "${{ matrix.profile }}")
        actions = yaml.safe_load((ROOT / guard / "action.yml").read_text())["runs"]["steps"]
        self.assertEqual(len(actions), 3)
        for step, platform, commands in zip(actions, ("Windows", "Windows", "macOS"), (
                ("sockscap-helper.exe", "denied.returncode != 2"),
                ("taomni-vnc-key-protocol", "ci_vnc_key_helper.py"),
                ("taomni-redirector", "taomni-sockscap-tools", "ci_redirector_bridge.py"))):
            self.assertEqual(step["if"], f"runner.os == '{platform}'")
            self.assertEqual(step["env"]["QA_RELEASE"], "${{ inputs.profile == 'release' }}")
            self.assertEqual(step["shell"], "bash")
            self.assertNotIn("continue-on-error", step)
            for command in commands:
                self.assertIn(command, step["run"])

    def test_required_batch_cannot_be_omitted_or_skipped_even_with_other_results(self):
        from contextlib import chdir
        for jobs in ({}, {"macos-hosts": {"result": "skipped"}}, {"macos-hosts": {"result": "abandoned"}}):
            with tempfile.TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                    os.environ, QA_MACOS_BATCH_REQUIRED="true", GITHUB_STEP_SUMMARY="step.md",
                    QA_JOB_RESULTS=json.dumps(jobs)):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False,
                                                     infrastructure_errors=[], failures=[])))
                self.assertEqual(ci_job_results.main(), 1)
                result = json.loads(path.read_bytes())
                self.assertFalse(result["report_ok"])
                self.assertEqual(result["infrastructure_errors"][0]["entry"], "macos-hosts")

    def test_batch_job_must_export_both_runtime_and_host_success(self):
        from contextlib import chdir
        for status in ({}, {"runtime_ready": "true"}, {"hosts_built": "true"},
                       {"runtime_ready": "true", "hosts_built": "true"}):
            jobs = {"macos-hosts": {"result": "success", "outputs": status}}
            with self.subTest(status=status), tempfile.TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                    os.environ, QA_MACOS_BATCH_REQUIRED="true", GITHUB_STEP_SUMMARY="step.md",
                    QA_JOB_RESULTS=json.dumps(jobs)):
                path = Path("qa-ui-auto-report/ci-summary.json")
                path.parent.mkdir()
                path.write_text(json.dumps(dict(report_ok=True, passed=False, infrastructure_errors=[], failures=[])))
                self.assertEqual(ci_job_results.main(), int(len(status) != 2))
                self.assertEqual(json.loads(path.read_bytes())["report_ok"], len(status) == 2)

    def test_each_nonempty_package_matrix_requires_its_own_success(self):
        from contextlib import chdir
        for platform in ("linux", "windows", "macos"):
            for wave in ("shared", "independent"):
                key = f"{platform}_{wave}"
                caller = f"packages-{platform}-{wave}"
                for selected, status in [(True, None), (True, "skipped"), (True, "success"), (False, "skipped")]:
                    matrix = json.dumps({"include": [{"module": "mfa"}]}) if selected else ""
                    jobs = {"plan": {"result": "success", "outputs": {key: matrix}}}
                    if status:
                        jobs[caller] = {"result": status}
                    with self.subTest(caller=caller, selected=selected, status=status), \
                            tempfile.TemporaryDirectory() as tmp, chdir(tmp), patch.dict(
                                os.environ, GITHUB_STEP_SUMMARY="step.md", QA_JOB_RESULTS=json.dumps(jobs),
                                QA_LINUX_OVERLAP_REQUIRED="false", QA_MACOS_BATCH_REQUIRED="false"):
                        path = Path("qa-ui-auto-report/ci-summary.json")
                        path.parent.mkdir()
                        path.write_text(json.dumps(dict(report_ok=True, passed=False,
                                                         infrastructure_errors=[], failures=[])))
                        ok = not selected or status == "success"
                        self.assertEqual(ci_job_results.main(), int(not ok))
                        result = json.loads(path.read_bytes())
                        self.assertIs(result["report_ok"], ok)
                        self.assertFalse(result["passed"])
                        self.assertEqual([e["entry"] for e in result["infrastructure_errors"]],
                                         [] if ok else [caller])
