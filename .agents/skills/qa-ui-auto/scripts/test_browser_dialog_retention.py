"""Offline preservation and active Core obligations for the Browser UI cutover."""
from __future__ import annotations

from copy import deepcopy
import hashlib
import json
from pathlib import Path
from shutil import copytree
from tempfile import TemporaryDirectory
import unittest

import yaml

from qa_ui_auto import browser_dialog_retention as retention
from qa_ui_auto.testcase import load_case
from qa_ui_auto.ui_contract_gen import CASES, PREFIX, REGISTRY, dialog_case, sync

PROXY = "TC-UIC-041-core-proxy-editing"
RAIL = ["nav-mode-home", "nav-mode-workspaces", "side-tab-sessions",
        "side-tab-explorer", "side-tab-notepad", "side-tab-taoffice", "side-tab-tools"]
LOCAL_RAIL = [*RAIL[:3], "side-tab-html-preview", *RAIL[3:]]
ARCHIVE = REGISTRY.parent / retention.ARCHIVE
OLD_RAIL_DIGEST = "5ae19faa325753f3e9a9707ff09b7a98ab7075704d4f66bc81cc5d72ed107776"


def selector(name):
    return f'[data-testid="{name}"]'


def read(path):
    return yaml.safe_load(path.read_text(encoding="utf8"))


def case_path(name):
    return CASES / (name + ".testcase.yaml")


def result_steps(case, name):
    group, = [item for item in case["verification"]["requirements"] if item["id"] == name]
    assert group["results"] == [point["step"] for point in group["checkpoints"]]
    return [case["steps"][index - 1] for index in group["results"]]


class HistoricalDialogs(unittest.TestCase):
    def test_regeneration_is_byte_stable_on_windows(self):
        with TemporaryDirectory() as directory:
            generated = Path(directory)
            self.assertEqual(sync(REGISTRY, generated, check=False), [])
            for slug in retention.CORE:
                case = case_path(PREFIX + slug)
                actual = (generated / case.name).read_bytes()
                self.assertNotIn(b"\r", actual)
                self.assertEqual(actual, case.read_bytes().replace(b"\r\n", b"\n"))

    def test_all_actual_previous_focus_cases_and_plugin_owners_are_frozen_outside_discovery(self):
        prior = read(ARCHIVE)
        self.assertEqual(prior["source"], "36fd55db92fccb9659924669f1d1d244352ac3d6")
        self.assertEqual({entry["slug"] for entry in prior["dialogs"]}, retention.RETIRED)
        self.assertEqual(set(prior["handoff"]), retention.RETIRED)
        count = checks = 0
        for entry in prior["dialogs"]:
            slug = entry["slug"]
            action = prior["handoff"][slug]
            self.assertIn("TASK-03D", action["tasks"])
            self.assertGreaterEqual(len(action["tasks"]), 2)
            self.assertTrue(action["recheck"].strip())
            path = ARCHIVE.parent / (PREFIX + slug + ".testcase.yaml")
            case = read(path)
            self.assertEqual(case, dialog_case(entry))
            self.assertFalse(case_path(case["id"]).exists())
            self.assertEqual(case["steps"][-1], {"assert_no_runtime_errors": None})
            self.assertIn({"press": "Shift+Tab"}, case["steps"])
            self.assertIn({"press": "Tab"}, case["steps"])
            self.assertIn({"assert_focus_on": selector(entry["return_to"])}, case["steps"])
            count += len(case["steps"])
            checks += sum(len(item["checkpoints"]) for item in case["verification"]["requirements"])
        self.assertEqual((count, checks), (104, 36))

    def test_a_missing_or_rewritten_frozen_case_blocks_checks_and_generation(self):
        with TemporaryDirectory() as directory:
            registry = Path(directory) / REGISTRY.name
            registry.write_bytes(REGISTRY.read_bytes())
            archived = registry.parent / retention.ARCHIVE
            copytree(ARCHIVE.parent, archived.parent)
            self.assertEqual(retention.verify(registry, read(registry), dialog_case), [])
            target = archived.parent / "TC-UIC-DLG-browser-retire-identity.testcase.yaml"
            actual = target.read_bytes()
            target.write_bytes(actual.replace(b"alertdialog", b"dialog"))
            destination = registry.parent / "cases"
            for check in (True, False):
                failures = sync(registry, destination, check)
                self.assertIn("evidence changed", failures[0])
                self.assertFalse(destination.exists())
            target.unlink()
            self.assertIn("must stay together", sync(registry, destination, True)[0])

    def test_active_registration_cannot_hide_a_case_or_drop_a_runtime_mode(self):
        for mutation in ("archive", "core", "mode", "local", "reactivate"):
            data = read(REGISTRY)
            if mutation == "archive":
                del data["retired_browser"]
            if mutation in {"core", "mode"}:
                core = next(row for row in data["dialogs"] if row["slug"] == "core-html-draft-close")
                if mutation == "core":
                    data["dialogs"].remove(core)
                else:
                    core["modes"] = ["browser"]
            if mutation == "local":
                data["dialogs"] = [row for row in data["dialogs"] if row["slug"] != "browser-local-proxy"]
            if mutation == "reactivate":
                data["dialogs"].append(read(ARCHIVE)["dialogs"][0])
            with self.subTest(mutation=mutation):
                self.assertTrue(retention.verify(REGISTRY, data, dialog_case))

    def test_active_ids_are_registered_exactly_once_and_historical_cases_are_not_scheduled(self):
        ci = CASES.parent / "ci"
        policy = read(ci / "policy.yaml")
        dependencies = read(ci / "dependencies.yaml")
        old = {PREFIX + slug for slug in retention.RETIRED}
        current = {PREFIX + slug for slug in retention.CORE} | {PROXY, PREFIX + "browser-local-proxy"}
        self.assertFalse(old.intersection(policy["cases"]))
        self.assertFalse(old.intersection(dependencies))
        self.assertFalse(old.intersection(cid for items in dependencies.values() for cid in items))
        for case_id in current:
            self.assertEqual(policy["cases"].count(case_id), 1)
            self.assertEqual(dependencies[case_id], [])
            case = load_case(case_path(case_id))
            self.assertIn("ui-contract", case.tags)


class LiveCoreDialogs(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.entries = {entry["slug"]: entry for entry in read(REGISTRY)["dialogs"]}

    def test_each_modal_still_checks_its_real_opener_focus_cycle_bounds_and_cancellation(self):
        for slug, (panel, opener) in retention.CORE.items():
            with self.subTest(slug=slug):
                entry = self.entries[slug]
                case = read(case_path(PREFIX + slug))
                self.assertEqual(case, dialog_case(entry))
                self.assertEqual(case["modes"], ["browser", "native"])
                steps = case["steps"]
                self.assertIn({"wait_for": selector(panel) + '[role="dialog"][aria-modal="true"]'}, steps)
                self.assertEqual(result_steps(case, "open"), [
                    {"assert_labelledby_text": {"selector": selector(panel), "equals": entry["heading"]}},
                    {"assert_element_geometry": {"selector": selector(panel), "min_width": 1,
                                                 "min_height": 1, "viewport_margin": 0}},
                    {"assert_focus_on": selector(entry.get("initial", entry["first"]))},
                ])
                review = entry["review"]
                key = "equals" if "equals" in review else "contains"
                self.assertEqual(result_steps(case, "review-target"), [{
                    "assert_text_equals" if key == "equals" else "assert_text": {
                        "selector": selector(review["field"]), key: review[key],
                    },
                }])
                self.assertEqual("UI-DLG-10" in case["ui_standard"], slug == "core-html-draft-close")
                self.assertEqual(result_steps(case, "focus-cycle"), [
                    {"assert_focus_on": selector(entry["last"])},
                    {"assert_focus_on": selector(entry["first"])},
                    {"assert_not_visible": selector(panel)},
                    {"assert_focus_on": selector(opener)},
                ])
                self.assertGreaterEqual(len(result_steps(case, "cancel-effects")), 2)
                self.assertEqual(steps[-1], {"assert_no_runtime_errors": None})

    def test_generic_dialog_matching_cannot_hide_an_ambiguous_or_missing_review_target(self):
        for review in (None, {}, {"field": "title"}, {"field": "url", "equals": ""},
                       {"field": "target", "equals": "one", "contains": "another"}):
            with self.assertRaisesRegex(ValueError, "review target"):
                dialog_case({**self.entries["core-quick-link"], "review": review})

    def test_missing_checkpoints_unreviewed_actions_and_early_discard_are_refused(self):
        opening = self.entries["core-html-draft-close"]
        for invalid in (
            [], [{"assert_visible": selector("html-dirty-banner")}],
            [{"click": selector("html-document-close")}, *opening["after_cancel"]],
            [{"press": "Enter", "expect": "unsafe"}],
            [{"assert_visible": selector("html-dirty-banner"), "expect": "keep"},
             {"click": selector("browser-close-save")}],
        ):
            with self.assertRaises(ValueError):
                dialog_case({**opening, "after_cancel": invalid})
        with self.assertRaises(ValueError):
            dialog_case({**self.entries["core-web-link-reset"], "after_cancel": [
                {"click": selector("confirm-dialog-confirm")},
            ]})

    def test_no_external_dispatch_or_confirmation_during_link_review(self):
        for slug in ("core-html-external-link", "core-quick-link"):
            case = dialog_case(self.entries[slug])
            assertions = result_steps(case, "cancel-effects")
            handoff, = [row["assert_system_open"] for row in assertions if "assert_system_open" in row]
            self.assertEqual(handoff["count"], 0)
            self.assertIn("browser_site", case["fixtures"])
            commands = [row["click"] for row in case["steps"] if "click" in row]
            self.assertNotIn(selector(self.entries[slug]["last"]), commands)
        self.assertIn({"activate_app_menu": {
            "submenu": "view", "item": "toggle-quick-connect", "macos_action": "toggle-quick-connect",
        }}, self.entries["core-quick-link"]["open"])

    def test_reset_confirmations_preserve_scope_and_block_execution(self):
        local = dialog_case(self.entries["core-html-preference-reset"])
        links = dialog_case(self.entries["core-web-link-reset"])
        self.assertIn({"assert_visible": selector("local-document-execution") + '[data-allowed="false"]'},
                      result_steps(local, "cancel-effects"))
        self.assertIn({"assert_visible": selector("web-links-system") + ":checked:enabled"},
                      result_steps(links, "cancel-effects"))
        for row in (local, links):
            self.assertIn({"assert_focus_on": selector("confirm-dialog-confirm")}, result_steps(row, "open"))
            self.assertEqual(result_steps(row, "first-control"), [{"assert_focus_on": selector("confirm-dialog-cancel")}])

    def test_offline_rail_and_source_are_checked_before_and_after_explicit_discard(self):
        case = dialog_case(self.entries["core-html-draft-close"])
        checks = result_steps(case, "cancel-effects")
        self.assertEqual([row["assert_items"]["equals"] for row in checks if "assert_items" in row],
                         [LOCAL_RAIL, RAIL])
        matches = [row["assert_file_open_bytes"] for row in checks if "assert_file_open_bytes" in row]
        self.assertEqual(matches, [{
            "path": "${fixture.file_open_root}/browser-link.html",
            "sha256": "${fixture.file_open_browser_link_sha}",
        }] * 2)
        steps = case["steps"]
        cancel = steps.index({"press": "Escape"})
        discard = steps.index({"click": selector("browser-close-discard")})
        self.assertLess(cancel, steps.index({"assert_visible": selector("html-dirty-banner")}))
        self.assertLess(steps.index({"assert_file_open_bytes": matches[0]}), discard)
        self.assertIn({"assert_file_open_bytes": matches[1]}, steps[discard + 1:])

    def test_restoring_the_single_retired_entry_reconstructs_all_original_rail_steps(self):
        path, = CASES.glob("TC-WS-002-*.testcase.yaml")
        rail = read(path)
        self.assertEqual([row["assert_items"]["equals"] for row in rail["steps"] if "assert_items" in row],
                         [RAIL, RAIL])
        old = deepcopy(rail["steps"][:31])
        old[9]["assert_items"]["equals"].insert(3, "side-tab-browser")
        content = json.dumps(old, sort_keys=True, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(content).hexdigest(), OLD_RAIL_DIGEST)
        steps = result_steps(rail, "CORE-RAIL-RETURN")
        self.assertIn({"assert_count": {"selector": selector("side-tab-browser"), "equal": 0}}, steps)
        self.assertIn({"assert_count": {"selector": selector("side-tab-html-preview"), "equal": 0}}, steps)
        self.assertEqual(steps[-1], {"assert_no_runtime_errors": None})

    def test_no_other_active_neighbor_requires_an_online_navigation_entry(self):
        old = ("side-tab-browser", "sidebar-tool-browser", "context-menu-item-browser")
        for path in CASES.rglob("*.testcase.yaml"):
            if path.name.startswith(("TC-BROWSER-", "TC-BV2-")):
                continue
            raw = path.read_text(encoding="utf8")
            if not any(item in raw for item in old):
                continue
            for row in yaml.safe_load(raw)["steps"]:
                if any(item in str(row) for item in old):
                    self.assertTrue("assert_not_visible" in row or
                                    row.get("assert_count", {}).get("equal") == 0, (path.name, row))

    def test_inline_proxy_cancellation_checks_focus_errors_and_authoritative_reopen(self):
        case = read(case_path(PROXY))
        self.assertEqual(case["modes"], ["browser", "native"])
        checks = result_steps(case, "VALIDATION-CANCEL")
        for field in ("app-proxy-port", "app-proxy-host"):
            self.assertIn({"press": {"selector": selector(field), "key": "Escape"}}, case["steps"])
            self.assertIn({"assert_focus_on": selector(field)}, checks)
            self.assertIn({"assert_not_visible": selector(field + "-error") + '[role="alert"]'}, checks)
        reopen = result_steps(case, "SEPARATE-OWNERS")
        self.assertIn({"assert_attribute": {"selector": selector("app-proxy-port"), "name": "value",
                                           "equals": "${fixture.browser_site_proxy_app_port}"}}, reopen)
        self.assertIn({"assert_attribute": {"selector": selector("module-network-mode"), "name": "value",
                                           "equals": "none"}}, reopen)
        self.assertEqual(case["steps"][-1], {"assert_no_runtime_errors": None})


if __name__ == "__main__":
    unittest.main()
