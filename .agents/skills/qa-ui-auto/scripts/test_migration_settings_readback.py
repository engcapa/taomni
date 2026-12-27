"""The UI contract keeps the real controls and compares a distinct persisted migration receipt."""
from pathlib import Path
import unittest
import yaml

class MigrationReadback(unittest.TestCase):
    def test_distinct_receipts_wrap_the_original_controls_without_changing_values(self):
        root = Path(__file__).resolve().parents[4]
        case = yaml.safe_load(next((root / "qa-ui-auto-tests/cases").glob("TC-FILE-OPEN-006-*.yaml")).read_text())
        steps = case["steps"]
        r = next(x for x in case["verification"]["requirements"] if x["id"] == "R-MIGRATION-READBACK")
        m = next(x for x in case["verification"]["requirements"] if x["id"] == "R4")
        checks = [steps[i-1] for i in r["results"]]
        expressions = [s["eval_readonly"]["expression"] for s in checks if "eval_readonly" in s]
        self.assertEqual(len(expressions), 3)
        self.assertIn('htmlScripts === false', expressions[0])
        for exp in expressions[1:]:
            self.assertIn("data-settings-revision", exp)
            self.assertIn("taomni.browser.localHtmlMigrated.v1", exp)
            self.assertIn("Number.isSafeInteger", exp)
        self.assertIn(" >= ", expressions[1]); self.assertIn(" > ", expressions[2])
        self.assertEqual([v["assert_attribute"]["equals"] for v in checks if "assert_attribute" in v], ["false", "true"])
        original = [steps[i-1]["assert_attribute"] for i in m["results"] if "assert_attribute" in steps[i-1]]
        for field, values in [("network", ["ask", "block"]), ("proxy-mode", ["custom", "none"])]:
            self.assertEqual([v["equals"] for v in original if v["selector"] == f'[data-testid="browser-local-html-{field}"]'][-1], values[-1])
            self.assertIn(values[0], [v["equals"] for v in original if v["selector"] == f'[data-testid="browser-local-html-{field}"]'])
        self.assertEqual(case["modes"], ["browser", "native"])
