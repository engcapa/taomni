"""Regression contracts for the QA frontend cache and target-scoped signers."""
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".agents/skills/qa-ui-auto/scripts"))
SPEC = importlib.util.spec_from_file_location(
    "qa_wait_artifact", ROOT / ".github/actions/qa-wait-artifact/wait_artifact.py")
wait = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(wait)


class FrontendRecoveryTests(unittest.TestCase):
    def test_restored_bytes_are_reused_only_after_strict_verification(self):
        steps = yaml.safe_load((ROOT / ".github/workflows/build-vnc-frontend.yml").read_text())["jobs"]["frontend"]["steps"]
        restore = next(i for i, step in enumerate(steps) if step.get("id") == "frontend-cache")
        verify = next(i for i, step in enumerate(steps) if step.get("id") == "verified-cache")
        build = next(i for i, step in enumerate(steps) if step.get("name") == "Build the frontend bundle")
        record = next(i for i, step in enumerate(steps) if "--record-cache" in step.get("run", ""))
        self.assertLess(restore, verify)
        self.assertLess(verify, build)
        self.assertLess(build, record)
        for step in steps[verify + 1:build + 1]:
            self.assertIn("steps.verified-cache.outputs.reusable != 'true'", step["if"])

        bash = shutil.which("bash")
        if os.name == "nt":
            bash = str(Path(shutil.which("git")).parents[1] / "bin/bash.exe")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # Exercise the actual hosted shell script against isolated frontend
            # bytes and a sibling sentinel, never the repository's build tree.
            (root / "scripts").mkdir()
            stage = root / "scripts/stage-vnc-frontend.py"
            shutil.copyfile(ROOT / "scripts/stage-vnc-frontend.py", stage)
            parent = root / "src-tauri/plugins/mail/dist"
            frontend = parent / "frontend"
            frontend.mkdir(parents=True)
            sentinel = parent / "other.txt"
            sentinel.write_text("preserve")
            outputs = root / "outputs"
            # CI has a `python` command; use this test's interpreter locally too.
            env = dict(os.environ, MODULE_SLUG="mail", CACHE_KEY="fixed-key",
                       CACHE_HIT="true", GITHUB_OUTPUT=str(outputs))
            script = steps[verify]["run"].replace("if python ", 'if "$PYTHON_EXECUTABLE" ')
            env["PYTHON_EXECUTABLE"] = sys.executable

            def receipt(operation):
                return subprocess.run([sys.executable, str(stage), operation, str(frontend), "fixed-key", "mail"],
                                      check=True, capture_output=True)

            def validate():
                outputs.write_text("")
                result = subprocess.run([bash, "-ec", script], cwd=root, env=env,
                                        check=True, text=True, capture_output=True)
                return result.stdout, outputs.read_text().strip()

            (frontend / "index.js").write_text("original")
            receipt("--record-cache")
            self.assertEqual(validate()[1], "reusable=true")
            self.assertEqual((frontend / "index.js").read_text(), "original")

            (frontend / "index.js").write_text("corrupted")
            stdout, output = validate()
            self.assertEqual(output, "reusable=false")
            self.assertIn("discarding it and rebuilding", stdout)
            self.assertFalse(frontend.exists())
            self.assertEqual(sentinel.read_text(), "preserve")

            frontend.mkdir()
            (frontend / "index.js").write_text("fresh trusted build")
            receipt("--record-cache")
            receipt("--verify-cache")
            self.assertEqual(validate()[1], "reusable=true")

            # A repo-level public asset must never be accepted into a module.
            (frontend / "remote-browser-status.html").write_text("unrelated")
            self.assertEqual(validate()[1], "reusable=false")
            self.assertFalse(frontend.exists())
            self.assertEqual(sentinel.read_text(), "preserve")

    def test_screenshot_config_excludes_core_public_assets(self):
        config = (ROOT / "src-tauri/plugins/screenshot/vite.config.ts").read_text()
        self.assertIn("publicDir: false", config)
        self.assertIn("screenshotOcrPlugin()", config)


def job(name, conclusion):
    return {"name": name, "status": "completed", "conclusion": conclusion}


class TargetSigningTests(unittest.TestCase):
    def test_broad_signed_runs_reserve_shared_hosted_producer_slots(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        condition = "(github.event_name == 'schedule' || inputs.scope != 'selected') && contains(needs.plan.outputs.native_matrix, 'signed-')"
        for platform, limit in (("linux", 4), ("windows", 2)):
            with self.subTest(platform=platform):
                consumer = jobs[f"execute-{platform}-native"]
                self.assertEqual(consumer["with"]["max_parallel"],
                                 "${{ " + condition + f" && {limit} || 8" + " }}")
                # Preserve exact per-shard signature waits and failure isolation.
                self.assertEqual(consumer["needs"], ["plan", f"build-{platform}"])
                self.assertEqual(consumer["with"]["matrix"],
                                 f"${{{{ needs.plan.outputs.{platform}_early }}}}")
        entry = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-entry.yml").read_text())["jobs"]["entry"]
        self.assertEqual(entry["strategy"]["max-parallel"], "${{ inputs.max_parallel }}")
        self.assertFalse(entry["strategy"]["fail-fast"])

    def test_sibling_build_cancellation_does_not_block_this_target(self):
        linux, = wait.packages("linux-x86_64", "key", ["signed-local-voice"])
        mac, = wait.packages("darwin-aarch64", "key", ["signed-local-voice"])
        windows, = wait.packages("windows-x86_64", "key", ["signed-local-voice"])
        jobs = [job(linux.builder, "success"), job(mac.builder, "cancelled"), job(windows.builder, "success")]
        self.assertIsNone(wait.producer_result(linux, jobs))
        self.assertIsNone(wait.producer_result(windows, jobs))
        self.assertEqual(wait.producer_result(mac, jobs), "cancelled")
        self.assertEqual(wait.producer_result(linux, jobs + [job(linux.signer, "success")]), "success")
        self.assertEqual(wait.producer_result(windows, jobs + [job(windows.signer, "failure")]), "failure")

    def test_shared_prerequisites_still_fail_affected_target(self):
        package, = wait.packages("windows-x86_64", "key", ["signed-screenshot"])
        for state in ("failure", "cancelled", "timed_out", "skipped"):
            self.assertEqual(wait.producer_result(package, [job(package.builder, state)]), state)
        for name in ("source", "desktop-frontend / frontend", "roster-mfa-frontend / frontend"):
            self.assertEqual(wait.producer_result(package, [job(f"{package.caller} / {name}", "failure")]), "failure")

    def test_signer_remains_source_and_target_bound_after_any_build_result(self):
        jobs = yaml.safe_load((ROOT / ".github/workflows/qa-modular-packages.yml").read_text())["jobs"]
        sign = jobs["sign"]
        self.assertIn("!cancelled()", sign["if"])
        self.assertIn("needs.source.result == 'success'", sign["if"])
        self.assertIn("(needs.build.result == 'success' || (inputs.native_builds == '' && needs.build.result != 'skipped'))", sign["if"])
        self.assertIn("needs.desktop-frontend.result == 'success'", sign["if"])
        self.assertIn("needs.roster-mfa-frontend.result == 'success'", sign["if"])
        download = next(step for step in sign["steps"] if step.get("uses") == "actions/download-artifact@v4")
        self.assertEqual(download["with"]["name"], "unsigned-module-${{ matrix.platform }}-${{ inputs.artifact_key || github.run_id }}")
        self.assertNotIn("continue-on-error", download)
        trust = next(step for step in sign["steps"] if step.get("name") == "Restrict QA signing to the official manifest and selected source")
        self.assertEqual(trust["run"], "python .github/scripts/qa_verify_module.py candidate")
        verifier = (ROOT / ".github/scripts/qa_verify_module.py").read_text()
        self.assertIn("assert observed == {'sourceSha': os.environ['MODULE_SOURCE_SHA'], "
                      "'platform': os.environ['MODULE_PLATFORM'], 'module': module}", verifier)
        self.assertIn("if not __debug__:", verifier)
        self.assertNotIn("continue-on-error", trust)
        stage = yaml.safe_load((ROOT / ".github/actions/qa-stage-apple/action.yml").read_text())["runs"]["steps"]
        self.assertIn('python .github/scripts/qa_verify_module.py "$candidate"', stage[1]["run"])
        self.assertEqual(stage[1]["env"]["MODULE_SOURCE_SHA"], "${{ github.sha }}")
        self.assertEqual(stage[1]["env"]["MODULE_PLATFORM"], "darwin-aarch64")
        self.assertNotIn("continue-on-error", stage[1])


if __name__ == "__main__":
    unittest.main()
