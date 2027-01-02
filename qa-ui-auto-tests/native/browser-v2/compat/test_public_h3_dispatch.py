"""The trusted GET never fans out or inherits controlled HTTPS trust."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[4]


class PublicGetDispatchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        workflow = ROOT / ".github/workflows/qa-tao-browser-compat.yml"
        cls.jobs = yaml.safe_load(workflow.read_bytes())["jobs"]

    def select(self, group, runner):
        script = self.jobs["select"]["steps"][0]["run"]
        before, body = script.split("python - <<'PY'\n")
        self.assertEqual(before.strip(), "")
        self.assertTrue(body.endswith("\nPY\n"))
        with tempfile.TemporaryDirectory() as temp:
            output = Path(temp) / "output"
            result = subprocess.run([sys.executable, "-I", "-c", body.removesuffix("PY\n")],
                                    cwd=temp, timeout=10, capture_output=True,
                                    env=dict(os.environ, CHECK=group, IMAGE=runner, GITHUB_OUTPUT=str(output)))
            if result.returncode:
                self.assertFalse(output.exists())
                return None
            return json.loads(output.read_text().removeprefix("targets=")) if output.exists() else []

    def test_public_get_needs_an_explicit_supported_desktop(self):
        for runner in ("windows-2025", "macos-15", "macos-15-intel"):
            self.assertEqual(self.select("public-h3", runner), [runner])
            self.assertIsNone(self.select("linux-public-h3", runner))
        self.assertEqual(self.select("linux-public-h3", "ubuntu-22.04"), [])
        self.assertIsNone(self.select("public-h3", "ubuntu-22.04"))
        for group in ("linux-public-h3", "public-h3"):
            self.assertIsNone(self.select(group, "all"))

    def test_short_windows_contract_job_cannot_select_a_desktop_group(self):
        self.assertEqual(self.select("windows-contracts", "windows-2025"), [])
        for runner in ("ubuntu-22.04", "macos-15", "macos-15-intel", "all"):
            self.assertIsNone(self.select("windows-contracts", runner))
        job = self.jobs["windows-checks"]
        self.assertEqual(job["if"], "inputs.group == 'windows-contracts'")
        self.assertEqual(job["runs-on"], "windows-2025")
        self.assertEqual(job["needs"], "select")
        self.assertEqual(job["env"], {"QA_GROUP": "${{ inputs.group }}"})
        self.assertEqual([step["run"] for step in job["steps"] if "run" in step],
                         ["python -B qa-ui-auto-tests/native/browser-v2/compat/windows_contracts.py"])
        self.assertEqual(job["steps"][-1]["with"]["path"].splitlines(), [
            "${{ runner.temp }}/browser-windows-contracts/checks.json",
            "${{ runner.temp }}/browser-windows-contracts/observer-calibration.json"])

    def test_no_temporary_trust_or_lab_on_public_get(self):
        steps = self.jobs["native"]["steps"]
        lab = [s for s in steps if "TAOMNI_QA_BROWSER_LAB" in s.get("env", {})]
        self.assertTrue(lab)
        for step in lab:
            self.assertNotIn("public-h3", step["if"])
            self.assertIn("inputs.group == 'stock'", step["if"])
            self.assertNotIn("!=", step["if"])
