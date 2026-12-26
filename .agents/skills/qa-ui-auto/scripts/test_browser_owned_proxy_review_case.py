"""Keep the real multi-window/identity review and independent listener obligations linked."""
from pathlib import Path
import unittest
import yaml

CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"
class BackgroundProxyScope(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.case = yaml.safe_load(next(CASES.glob("TC-BROWSER-046-*.yaml")).read_text())

    def test_old_and_new_authorities_observed_before_candidate_edit(self):
        steps = self.case["steps"]
        at = lambda verb, part: next(i for i,s in enumerate(steps, 1) if verb in s and part in str(s[verb]))
        changed = at("click", "QA Foreground")
        candidate = at("fill", "browser_site_proxy_custom_port")
        scoped = steps[changed:candidate-1]
        self.assertEqual([next(iter(s["switch_window"].values())) for s in scoped if "switch_window" in s],
                         ['[data-testid="browser-window"]', '[data-testid="browser-workspace"][data-window-kind="main"]'])
        self.assertTrue(any("Page A" in str(s.get("assert_text", "")) for s in scoped))
        self.assertTrue(any(s.get("assert_attribute",{}).get("name")=="data-origin" for s in scoped))
        self.assertFalse(any("browser-address" in str(s.get("fill", "")) for s in scoped))

    def test_anonymous_impact_cancel_and_both_listeners_remain_required(self):
        r=next(r for r in self.case["verification"]["requirements"] if r["id"]=="R-OWNER")
        checkpoints=[self.case["steps"][i-1] for i in r["results"]]
        self.assertTrue(any("browser-leave-reload-count" in str(s) for s in checkpoints))
        self.assertTrue(any("Page A" in s.get("eval_readonly",{}).get("expression","") for s in checkpoints))
        self.assertTrue(any("app-proxy-write-status" in str(s) for s in checkpoints))
        routes=[s["assert_site_requests"] for s in checkpoints if "assert_site_requests" in s]
        self.assertEqual([(r["route"],r["role"],r["path"],r.get("count",r.get("at_least"))) for r in routes],
                         [("app","proxy","/a",1),("custom","proxy","/a",0)])
        self.assertTrue(any("browser-leave-cancel" in str(s.get("assert_focus_on","")) for s in self.case["steps"]))
