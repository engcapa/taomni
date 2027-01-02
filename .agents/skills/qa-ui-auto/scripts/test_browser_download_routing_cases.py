"""Verify input/observation contracts from hosted run 51205577067 (no UI execution)."""
from pathlib import Path
import unittest

import yaml

from qa_ui_auto.behavior_contract import validate_contract


CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests" / "cases"


def load(number):
    return yaml.safe_load(next(CASES.glob(f"TC-BROWSER-{number:03}-*.testcase.yaml")).read_text(encoding="utf-8"))


class BrowserCaseEntryContracts(unittest.TestCase):
    def test_choosers_and_their_independent_observers_use_the_declared_sandbox(self):
        directory = "${fixture.browser_site_download_dir}/"
        for number, chosen, observations in (
            (37, ["risk-cancelled.html", "risk-approved.html"], ["risk-cancelled.html", "risk-approved.html"]),
            (38, ["report.bin", "report.bin"], ["report.bin", "report (2).bin", "report.bin"]),
            (39, ["route.bin"], ["route.bin"]),
        ):
            with self.subTest(case=number):
                case = load(number)
                self.assertIn("browser_site", case["fixtures"])
                self.assertEqual(validate_contract(case), [])
                selected = [s["save_download_path"] for s in case["steps"] if "save_download_path" in s]
                observed = [s["assert_browser_download"] for s in case["steps"] if "assert_browser_download" in s]
                self.assertEqual([x["path"] for x in selected], [directory + n for n in chosen])
                self.assertTrue(all(x["action"] == "choose" for x in selected))
                self.assertEqual([x["path"] for x in observed], [directory + n for n in observations])
                for obs in observed:
                    if obs["path"] == directory + "risk-cancelled.html":
                        self.assertIs(obs["absent"], True)
                    else:
                        self.assertEqual(obs["size"], "${fixture.browser_site_download_size}")
                        self.assertEqual(obs["sha256"], "${fixture.browser_site_download_sha256}")

    def test_paused_route_case_starts_from_an_independently_confirmed_distinct_endpoint(self):
        case = load(39); steps = case["steps"]
        port = "${fixture.browser_site_proxy_custom_port}"
        read = lambda key: {"assert_attribute": {"selector": f'[data-testid="browser-proxy-{key}"]', "name": "value",
                                                "equals": "127.0.0.1" if key == "host" else port}}
        before = [steps.index(read(key)) for key in ("host", "port")]
        offer = next(i for i, step in enumerate(steps) if "browser_site_click" in step)
        pause = steps.index({"click": '[data-testid="browser-download-pause"]'})
        select = next(i for i,step in enumerate(steps) if step.get("select_option", {}).get("value") == "app")
        resume = steps.index({"click": '[data-testid="browser-download-resume"]'})
        ask = steps.index({"wait_for": '[data-testid="browser-download-route-dialog"]'})
        self.assertLess(max(before), offer); self.assertLess(offer, pause)
        self.assertLess(pause, select); self.assertLess(select, resume); self.assertLess(resume, ask)
        self.assertTrue(set(i+1 for i in before) <= set(case["verification"]["requirements"][0]["results"]))

    def test_adapter_draft_and_reopened_setting_compare_the_live_input_value(self):
        case = yaml.safe_load(next(CASES.glob("TC-MOBILE-004-*.testcase.yaml")).read_text(encoding="utf-8"))
        steps = case["steps"]
        selector = '[data-testid="feishu-custom-route-host"]'
        name = "qa-adapter-route.invalid"
        edits = [i for i, step in enumerate(steps) if step.get("fill") == {"selector": selector, "value": name}]
        values = [i for i, step in enumerate(steps) if step.get("assert_attribute") == {
            "selector": selector, "name": "value", "equals": name,
        }]
        saves = [i for i, step in enumerate(steps) if step.get("click") == '[data-testid="feishu-save"]']
        self.assertEqual(len(edits), 1)
        self.assertEqual(len(values), 3)
        self.assertLess(edits[0], values[0])
        self.assertEqual([s for s in saves if s > edits[0]], saves[-2:])
        mode = '[data-testid="feishu-proxy-mode"]'
        for i in values[:2]:
            self.assertEqual(steps[i - 1]["select_option"], {"selector": mode, "value": "custom"})
        for before, save, after in zip(values[:2], saves[-2:], values[1:], strict=True):
            self.assertLess(before, save)
            self.assertLess(save, after)
            self.assertEqual(steps[save + 1], {"wait_for": '[data-testid="feishu-saved"]'})
            self.assertIn({"click": '[data-testid="ribbon-settings"]'}, steps[save:after])
        self.assertEqual(steps[values[-1] - 1]["assert_items"], {
            "selector": mode + " option:checked", "attribute": "value", "equals": ["custom"],
        })
        self.assertEqual(steps[values[-1] + 1]["assert_items"], {
            "selector": '[data-testid="feishu-custom-route-port"]', "attribute": "value", "equals": ["7891"],
        })

    def test_decision_is_observed_after_the_real_markdown_anchor_click(self):
        case = load(42)
        self.assertEqual(validate_contract(case), [])
        steps = case["steps"]
        link = '[data-testid="markdown-editor"] a[href="https://example.test"]'
        source = steps.index({"assert_text": {"selector": '[data-testid="markdown-editor"]', "contains": "Live table"}})
        visible = steps.index({"assert_visible": link})
        clicked = steps.index({"click": link})
        work = next(i for i, s in enumerate(steps) if i > clicked and s.get("assert_text", {}).get("contains") == "Work Rules")
        active = steps.index({"assert_visible": '[data-testid="browser-tab"][data-active="true"]'})
        address = next(i for i,s in enumerate(steps) if "browser-address" in s.get("eval_readonly", {}).get("expression", ""))
        system = next(i for i,s in enumerate(steps) if s.get("assert_system_open", {}).get("count") == 0)
        self.assertLess(source, visible); self.assertLess(visible, clicked)
        self.assertLess(clicked, work); self.assertLess(work, active)
        self.assertLess(active, address); self.assertLess(address, system)
        req = case["verification"]["requirements"][0]
        self.assertIn(clicked + 1, req["actions"])
        self.assertTrue({i + 1 for i in (source, visible, work, active, address, system)} <= set(req["results"]))


if __name__ == "__main__":
    unittest.main()
