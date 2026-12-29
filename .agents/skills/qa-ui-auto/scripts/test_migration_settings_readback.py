"""Separate the inactive legacy source, the stored Core choice and effective execution."""
import hashlib
import json
from pathlib import Path
import unittest

import yaml


class MigrationReadback(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        root = Path(__file__).resolve().parents[4]
        path, = (root / "qa-ui-auto-tests/cases").glob("TC-FILE-OPEN-006-*.yaml")
        cls.case = yaml.safe_load(path.read_text(encoding="utf8"))
        cls.steps = cls.case["steps"]
        cls.requirements = {r["id"]: r for r in cls.case["verification"]["requirements"]}

    def checks(self, name):
        return [self.steps[i - 1] for i in self.requirements[name]["results"]]

    def test_distinct_receipts_wrap_the_actual_control_without_a_legacy_migration(self):
        checks = self.checks("R-MIGRATION-READBACK")
        expressions = [s["eval_readonly"]["expression"] for s in checks if "eval_readonly" in s]
        self.assertEqual(len(expressions), 3)
        self.assertIn("htmlScripts === false", expressions[0])
        for exp in expressions[1:]:
            self.assertIn("data-settings-revision", exp)
            self.assertIn('localStorage.getItem("taomni.browser.localHtmlMigrated.v1") === null', exp)
            self.assertIn("Number.isSafeInteger", exp)
        self.assertTrue(expressions[1].endswith(" === 0"))
        self.assertTrue(expressions[2].endswith(" > 0"))
        switches = [step["assert_attribute"] for step in checks if "assert_attribute" in step]
        self.assertEqual(switches, [
            {"selector": '[data-testid="local-document-scripts"]', "name": "aria-checked", "equals": value}
            for value in ["false", "true"]
        ])
        self.assertIn({"assert_visible": '[data-testid="local-document-migration"][data-stored="false"]'}, checks)
        self.assertIn({"wait_for": '[data-testid="local-document-migration"][data-stored="true"]'}, checks)

    def test_requires_native_staging_and_preview_pending_before_and_after_window_reload(self):
        checks = self.checks("R4")
        status = """document.querySelector("[data-settings-revision]")?.dataset.status === ('${cfg.app.mode}' === 'native' ? 'staged' : 'pending')"""
        for i in (45, 91):
            check = {"eval_readonly": {"expression": status, "expect_truthy": True}}
            self.assertEqual(self.steps[i - 1], check)
            self.assertIn(check, checks)
        self.assertEqual(self.steps[66], {"reload_window": None})

    def test_preserves_original_ask_and_custom_proxy_while_execution_remains_blocked(self):
        checks = self.checks("R4")
        old = [s["assert_localstorage"]["contains"] for s in checks if "assert_localstorage" in s]
        self.assertGreaterEqual(old.count('"htmlProxyMode":"custom"'), 2)
        self.assertGreaterEqual(old.count('"htmlNetwork":"ask"'), 2)
        self.assertIn('"host":"127.0.0.1"', old)
        self.assertIn('"port":18080', old)
        self.assertEqual(checks.count({"assert_visible": '[data-testid="local-document-execution"][data-allowed="false"]'}), 3)
        self.assertIn({"assert_focus_on": '[data-testid="confirm-dialog-cancel"]'}, checks)
        self.assertIn({"assert_focus_on": '[data-testid="local-document-scripts"][aria-checked="false"]'}, checks)
        self.assertIn({"click": '[data-testid="confirm-dialog-confirm"]'}, self.steps)
        self.assertEqual(self.case["modes"], ["browser", "native"])

    def test_retains_unrelated_workspace_bytes_markdown_office_and_reset_steps(self):
        # The move to Core replaced steps 39-65 and 88-97 only. Compare all
        # other steps to the reviewed pre-transition TC-FILE-OPEN-006.
        self.assertEqual(len(self.steps), 104)
        retained = self.steps[:38] + self.steps[65:87] + self.steps[97:]
        raw = json.dumps(retained, sort_keys=True, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(raw).hexdigest(),
                         "c8168ad88e715b905f2390a297abcad8417c14f273d5d4d9bb153bca0b10184d")
