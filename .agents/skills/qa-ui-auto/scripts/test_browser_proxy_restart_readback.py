"""After a real process restart, independent settings readers must both be ready."""
import unittest
from pathlib import Path
import yaml

CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"


class OriginalProxyReadback(unittest.TestCase):
    def test_waits_for_present_control_not_for_the_expected_value(self):
        case = yaml.safe_load(next(CASES.glob("TC-BROWSER-020-*.yaml")).read_text())
        steps = case["steps"]
        restart = next(i for i, step in enumerate(steps) if "native_restart_app" in step)
        port = '[data-search-id="app-proxy"] input[aria-label="Port"]'
        mode = '[data-testid="browser-proxy-mode"]:has(option[value="none"]:checked)'
        exact = {"assert_attribute": {"selector": port, "name": "value",
                                      "equals": "${fixture.browser_site_closed_port}"}}
        index = steps.index(exact, restart+1)
        self.assertEqual(steps[index-1],
                         {"assert_visible": f'[data-testid="settings-panel"]:has({port}) {mode}'})
        self.assertNotIn('browser_site_closed_port', steps[index-1]["assert_visible"])
        self.assertLess(restart, index-1)
        self.assertIn({"assert_attribute": {"selector": port, "name": "value",
                                           "equals": "${fixture.browser_site_closed_port}"}}, steps[:restart])
        self.assertTrue(any(index in r['results'] and index+1 in r['results']
                            for r in case['verification']['requirements']))
