"""Exercise the real workflow input digest and signed frontend receipt boundary."""
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[4]
WORKFLOW = ".github/workflows/build-vnc-frontend.yml"
STAGE = runpy.run_path(str(ROOT / "scripts/stage-vnc-frontend.py"))


class FrontendCacheTests(unittest.TestCase):
    def test_same_commit_checkouts_are_shallow_bounded_and_retry_only_once(self):
        steps = yaml.safe_load((ROOT / WORKFLOW).read_text())["jobs"]["frontend"]["steps"]
        first, retry = [step for step in steps if step.get("uses", "").startswith("actions/checkout@")]
        self.assertTrue(first["continue-on-error"])
        self.assertEqual(first["id"], "checkout")
        self.assertEqual(retry["if"], "${{ !cancelled() && steps.checkout.outcome != 'success' }}")
        self.assertFalse(retry.get("continue-on-error", False))
        self.assertLess(first["timeout-minutes"] + retry["timeout-minutes"], 10)
        for step in (first, retry):
            self.assertEqual(step["with"]["ref"], "${{ github.workflow_sha }}")
            self.assertFalse(step["with"]["persist-credentials"])
            self.assertEqual(step["with"]["fetch-depth"],
                             "${{ inputs.source == github.workflow_sha && 1 || 0 }}")
        guard = next(s for s in steps if s.get("id") == "inputs")
        self.assertLess(steps.index(retry), steps.index(guard))
        self.assertIn('git diff --quiet HEAD "${MODULE_SOURCE}^{commit}"', guard["run"])

    def test_cache_receipt_rejects_changed_key_or_bytes_before_signing(self):
        with tempfile.TemporaryDirectory() as tmp:
            built = Path(tmp)
            entry = built / "index.js"
            entry.write_text("original")
            receipt = STAGE["cache_receipt"]
            receipt(built, "mail", "key", verify=False)
            receipt(built, "mail", "key", verify=True)
            with self.assertRaises(ValueError):
                receipt(built, "mail", "other", verify=True)
            entry.write_text("changed")
            with self.assertRaises(ValueError):
                receipt(built, "mail", "key", verify=True)

    def test_workflow_binds_after_cache_validation_and_before_upload(self):
        steps = yaml.safe_load((ROOT / WORKFLOW).read_text())["jobs"]["frontend"]["steps"]
        verify = next(i for i, step in enumerate(steps) if "--verify-cache" in step.get("run", ""))
        save = next(i for i, step in enumerate(steps) if step.get("uses") == "actions/cache/save@v4")
        bind = next(i for i, step in enumerate(steps) if "--receipt " in step.get("run", ""))
        upload = next(i for i, step in enumerate(steps) if step.get("uses") == "actions/upload-artifact@v4")
        self.assertTrue(verify < save < bind < upload)
        self.assertNotIn("if", steps[verify])
        self.assertTrue(steps[save]["continue-on-error"])

    def test_real_content_key_covers_recipe_shared_files_and_module_sources(self):
        steps = yaml.safe_load((ROOT / WORKFLOW).read_text())["jobs"]["frontend"]["steps"]
        script = next(step["run"] for step in steps if step.get("id") == "inputs")
        bash = shutil.which("bash")
        if os.name == "nt":
            bash = Path(shutil.which("git")).parents[1] / "bin/bash.exe"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, MODULE_SOURCE="HEAD", MODULE_SLUG="mfa", GITHUB_OUTPUT="outputs")

            def git(*args):
                subprocess.run(["git", *args], cwd=root, check=True, capture_output=True)

            def key(path):
                target = root / path
                target.parent.mkdir(exist_ok=True, parents=True)
                target.write_text("changed")
                git("add", path)
                git("-c", "user.name=QA", "-c", "user.email=qa@example.com", "commit", "-qm", "input")
                subprocess.run([bash, "-ec", script], cwd=root, env=env, check=True, capture_output=True)
                return (root / "outputs").read_text().splitlines()[-1]

            git("init", "-q")
            last = key("package.json")
            for name in [WORKFLOW, "tsconfig.json", ".cargo/config.toml", "src/lib/mfa/base32.ts",
                         "src-tauri/plugins/mfa/renderer/entry.tsx", "src/styles/ui-foundations.css",
                         "src-tauri/crates/taomni-plugin-api/frontend/ui/Button.tsx"]:
                current = key(name)
                self.assertNotEqual(last, current, name)
                last = current
            self.assertEqual(last, key("src-tauri/plugins/mail/renderer/other.tsx"))
