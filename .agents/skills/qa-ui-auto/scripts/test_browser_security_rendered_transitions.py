"""Verify observable transitions without replacing the original exact assertions."""
import unittest
from pathlib import Path
import yaml

ROOT = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"


def case(number):
    return yaml.safe_load(next(ROOT.glob(f"TC-BROWSER-{number}-*.yaml")).read_text())


class RenderedTransitions(unittest.TestCase):
    def test_site_inspection_waits_for_the_current_fields_then_checks_the_exact_origin_twice(self):
        steps = case("055")["steps"]
        ready = '[data-testid="browser-site-dialog"] [aria-busy="false"] [data-testid="browser-site-origin"]'
        origin = '[data-testid="browser-site-origin"]'
        wanted = '${fixture.browser_site_origin}'
        ordering = [
            {"click": '[data-testid="browser-site-info"]'},
            {"wait_for": '[data-testid="browser-site-dialog"]'},
            {"wait_for": ready},
            {"assert_attribute": {"selector": origin, "name":"data-origin", "equals":wanted}},
            {"assert_text_equals": {"selector": origin, "equals":wanted}},
            {"wait_for": '[data-testid="browser-site-certificate"]'},
            {"click": '[data-testid="browser-site-close"]'},
        ]
        self.assertEqual(sorted(steps.index(s) for s in ordering), [steps.index(s) for s in ordering])
        self.assertNotIn("sleep", [next(iter(s)) for s in steps])

    def test_batch_discard_waits_for_other_tabs_to_leave_before_snapshot(self):
        self.check_batch_discard(case("002"), "R5")
        core = next(ROOT.glob("TC-BV2-OFFLINE-CLOSE-001-*.yaml"))
        self.check_batch_discard(yaml.safe_load(core.read_text(encoding="utf8")), "RETRY-REMAINING")

    def check_batch_discard(self, data, requirement):
        steps = data["steps"]
        local = '[data-testid="html-document-tab"][data-kind="local"]'
        count = steps.index({"assert_count": {"selector": local, "equal": 1}},
                            steps.index({"click": '[data-testid="browser-close-discard"]'}))
        self.assertEqual(steps[count - 2:count], [
            {"assert_not_visible": '[data-testid="browser-close-dialog"]'},
            {"wait_for": {"selector": local + ':not([data-active="true"])', "state": "detached"}},
        ])
        batch = next(r for r in data["verification"]["requirements"] if r["id"] == requirement)
        self.assertIn(count + 1, batch["results"])
        self.assertIn(count + 2, batch["results"])
        self.assertEqual(steps[count + 1], {"assert_visible": '[data-testid="html-dirty-banner"]'})
        self.assertEqual(steps[count + 2]["assert_file_open_bytes"]["sha256"], "${fixture.file_open_next_sha}")

    def test_settings_search_releases_focus_before_the_single_switch_click(self):
        toggle = '[data-testid="app-proxy-enabled"]'
        for number in ("020", "046"):
            with self.subTest(number=number):
                data = case(number)
                steps = data["steps"]
                switch = steps.index({"click": toggle})
                self.assertEqual(steps.count({"click": toggle}), 1)
                self.assertEqual(steps[switch - 2:switch], [
                    {"press": {"selector": '[data-testid="settings-search-input"]', "key": "Tab"}},
                    {"wait_for": toggle + '[aria-checked="false"]'},
                ])
                self.assertEqual(steps[switch + 1], {"wait_for": toggle + '[aria-checked="true"]'})
                self.assertIn("Proxy host", steps[switch + 2]["wait_for"])
                self.assertTrue(any("assert_site_requests" in step for step in steps[switch + 2:]))

    def test_authenticated_routes_verify_stored_credentials_and_current_owner_before_original_url(self):
        for number in ("073", "074", "075", "076"):
            with self.subTest(case=number):
                data = case(number)
                steps = data["steps"]
                checks = {row["step"] for row in data["verification"]["requirements"][0]["checkpoints"]}
                def find(key, marker):
                    return next(i for i, step in enumerate(steps, 1) if key in step and marker in str(step[key]))
                order = [find("fill", "browser-proxy-password"), find("assert_disabled", "browser-proxy-save"),
                         find("click", "browser-proxy-password-store"), find("wait_for", "browser-proxy-save"),
                         find("click", "browser-proxy-save"), find("assert_not_visible", "browser-proxy-modal"),
                         find("assert_attribute", "browser-proxy-host"), find("assert_attribute", "browser-proxy-port"),
                         find("wait_for", 'data-has-password="true"'), find("assert_visible", ":placeholder-shown"),
                         find("wait_for", 'data-route-state="applied"'), find("fill", "/probe-page"),
                         find("assert_site_events", "proxy-auth-")]
                self.assertEqual(order, sorted(set(order)))
                self.assertTrue({order[i] for i in (1, 3, 5, 6, 7, 8, 9, 10, 12)} <= checks)
                for route in ("direct", "system"):
                    self.assertTrue(any(v.get("route")==route and v.get("count")==0
                                        for row in steps if (v:=row.get("assert_site_requests"))))
                # Never read back protected field contents to test whether a credential exists.
                self.assertFalse(any("password" in str(row.get("assert_attribute",{}).get("selector","")) for row in steps))

    def test_authenticated_routes_do_not_treat_a_welcome_screen_as_an_unlocked_vault(self):
        for n in ("073", "074", "075", "076"):
            with self.subTest(case=n):
                data = case(n)
                steps = data["steps"]
                self.assertIn("reset_db", data["fixtures"])
                badge = '[data-testid="vault-state-badge"]'
                empty = steps.index({"assert_text_equals": {"selector": badge, "equals": "empty"}})
                self.assertEqual(steps[empty + 1], {"click": '[data-testid="vault-init-button"]'})
                self.assertEqual(steps[empty + 2], {"wait_for": '[data-testid="vault-setup-dialog"]'})
                self.assertEqual(list(steps[empty + 3]), ["vault_first_run"])
                self.assertEqual(steps[empty + 4], {"assert_text_equals": {"selector": badge, "equals": "unlocked"}})
                self.assertEqual(steps[empty + 5], {"assert_visible": '[data-testid="vault-lock-button"]:enabled'})
                first_proxy_password = next(i for i, s in enumerate(steps)
                                            if "browser-proxy-password" in s.get("fill", {}).get("selector", ""))
                self.assertLess(empty + 5, first_proxy_password)
                self.assertFalse(any("vault-unlock-pw" in s.get("fill", {}).get("selector", "") for s in steps))
                verified = next(r for r in data["verification"]["requirements"] if r["id"] == "V-VAULT")
                self.assertEqual(verified["results"], [empty + 1, empty + 3, empty + 5, empty + 6])

    def test_each_persisted_count_wait_is_followed_by_its_exact_assertion(self):
        expected = {
            "056": [("data-rule-count", "1"), ("data-rule-count", "0")],
            "057": [("data-rule-count", "1"), ("data-rule-count", "0")],
            "058": [("data-count", "3"), ("data-count", "1"), ("data-cleared", "1")],
        }
        for number, pairs in expected.items():
            with self.subTest(case=number):
                z = case(number)
                for attribute, value in pairs:
                    i = next(i for i, s in enumerate(z["steps"])
                             if s.get("assert_attribute", {}).get("name") == attribute
                             and s["assert_attribute"]["equals"] == value)
                    selector = z["steps"][i]["assert_attribute"]["selector"]
                    self.assertEqual(z["steps"][i-1], {"wait_for": f'{selector}[{attribute}="{value}"]'})
                    self.assertIn(i+1, z["verification"]["requirements"][0]["results"])

    def test_main_owner_is_distinct_from_the_detached_browser_chrome(self):
        z = case("046")
        selectors = [s["switch_window"]["selector"] for s in z["steps"] if "switch_window" in s]
        self.assertIn('[data-testid="browser-window"]', selectors)
        self.assertIn('[data-testid="browser-workspace"][data-window-kind="main"]', selectors)
        self.assertNotIn('[data-testid="browser-workspace"]', selectors)
        steps = z["steps"]

        def index(key, value):
            return next(i for i, step in enumerate(steps) if step == {key: value})

        added = index("click", '[data-testid="browser-new-tab"]')
        detached = index("click", '[data-testid="browser-tab-menu-move-detached"]')
        returned = next(
            i for i, step in enumerate(steps)
            if step.get("switch_window", {}).get("selector", "").endswith('[data-window-kind="main"]')
        )
        self.assertLess(added, detached)
        self.assertLess(detached, returned)
        self.assertEqual(steps[added + 1], {"wait_for": '[data-testid="browser-tab"][data-active="false"]'})
        self.assertEqual(steps[added + 2]["assert_count"]["equal"], 2)
        self.assertEqual(steps[returned + 1]["assert_count"]["equal"], 1)
        self.assertEqual(steps[returned + 2], {"assert_visible": '[data-testid="browser-identity"]'})

    def test_portable_only_restore_must_unlock_the_existing_vault_after_real_relaunch(self):
        z = case("049")
        steps = z["steps"]
        anchor = steps.index({"native_confirm_restore_relaunch": None})
        password = next(s["vault_first_run"] for s in steps if "vault_first_run" in s)
        self.assertEqual(steps[anchor + 1:anchor + 7], [
            {"wait_for": '[data-testid="vault-unlock-dialog"]'},
            {"assert_disabled": '[data-testid="vault-unlock-confirm"]'},
            {"fill": {"selector": '[data-testid="vault-unlock-pw"]', "value": password}},
            {"click": '[data-testid="vault-unlock-confirm"]'},
            {"assert_not_visible": '[data-testid="vault-unlock-dialog"]'},
            {"click": '[data-testid="side-tab-browser"]'},
        ])
        self.assertTrue(any(s.get("assert_text", {}).get("contains") == "QA Restored Identity"
                            for s in steps[anchor + 7:]))

    def test_restored_directory_has_one_pressed_restored_choice_and_privacy_defaults_are_exact(self):
        choice = '[data-testid="browser-identity-current"][data-identity-name="QA Restored Identity"]'
        restored = case("049")
        steps = restored["steps"]
        i = steps.index({"assert_visible": choice})
        self.assertEqual(steps[i + 1], {"assert_attribute": {"selector": choice, "name": "aria-pressed", "equals": "true"}})
        self.assertEqual(steps[i + 2]["assert_count"], {"selector": '[data-testid="browser-identity-dialog"] [data-identity-select][data-identity-name="QA Restored Identity"]', "equal": 1})
        self.assertTrue(set(range(i + 1, i + 4)) <= set(restored["verification"]["requirements"][0]["results"]))
        privacy = case("058")["steps"]
        k = privacy.index({"assert_count": {"selector": '[data-testid="browser-privacy-category"]:checked', "equal": 3}})
        self.assertEqual(privacy[k - 3:k], [
            {action: f'[data-testid="browser-privacy-category"][data-category="{category}"]:checked'}
            for action, category in (("wait_for", "history"), ("assert_visible", "cookies"), ("assert_visible", "cache"))
        ])

    def test_global_port_completion_refusal_and_persisted_readback_are_distinct(self):
        port = '[data-search-id="app-proxy"] input[aria-label="Port"]'
        listener = "${fixture.browser_site_proxy_app_port}"
        for number, key, invalid_marker in (("019", "Escape", "aria-invalid"), ("046", "Tab", "role")):
            with self.subTest(number=number):
                data = case(number)
                steps = data["steps"]
                invalid = steps.index({"fill": {"selector": port, "value": "90000"}})
                transition = steps.index({"press": {"selector": port, "key": key}}, invalid)
                self.assertLess(invalid, transition)
                verification = next(r for r in data["verification"]["requirements"] if "port" in r["id"].lower())
                checked = [steps[n-1] for n in verification["results"]]
                self.assertTrue(any(invalid_marker in str(row) for row in checked))
                self.assertTrue(any(row == {"assert_attribute": {"selector": port, "name": "value", "equals": listener}}
                                    for row in checked))
                self.assertTrue(any(row == {"assert_attribute": {"selector": port, "name": "value",
                                                                  "equals": listener if key == "Escape" else "3128"}}
                                    for row in steps[transition+1:transition+3]))
        direct = case("020")["steps"]
        for i, row in enumerate(direct):
            if row.get("fill", {}).get("selector") == port:
                self.assertEqual(direct[i+1], {"press": {"selector": port, "key": "Tab"}})

    def test_background_proxy_review_uses_configured_listener_and_proves_cancel_did_not_change_it(self):
        z = case("046")
        steps = z["steps"]
        port = '[data-search-id="app-proxy"] input[aria-label="Port"]'
        live = "${fixture.browser_site_proxy_app_port}"
        other = "${fixture.browser_site_proxy_custom_port}"
        direct = '[data-testid="browser-proxy-mode"]:has(option[value="none"]:checked)'
        enable = steps.index({"click": '[data-testid="app-proxy-enabled"]'})
        first = steps.index({"fill": {"selector": port, "value": live}})
        select = steps.index({"select_option": {"selector": '[data-testid="browser-proxy-mode"]', "value": "app"}})
        edit = steps.index({"fill": {"selector": port, "value": other}})
        cancel = steps.index({"click": '[data-testid="browser-leave-cancel"]'})
        self.assertTrue(enable < first < select < edit < cancel)
        self.assertEqual(steps[edit - 2], {"wait_for": direct})
        for observed in (steps[edit - 1], steps[cancel + 2]):
            self.assertEqual(observed, {"assert_attribute": {"selector": port, "name": "value", "equals": live}})
        self.assertIn(cancel + 3, z["verification"]["requirements"][0]["results"])

    def test_history_actions_require_observed_enabled_controls_and_original_titles(self):
        steps = case("002")["steps"]
        for direction, expected_title in [("back", "Page A"), ("forward", "Page B")]:
            selector = f'[data-testid="browser-{direction}"]'
            i = steps.index({"click": selector})
            self.assertEqual(steps[i - 2:i], [
                {"wait_for": selector + ":not(:disabled)"}, {"assert_enabled": selector},
            ])
            self.assertEqual(steps[i + 1]["assert_text"]["contains"], expected_title)
            self.assertEqual(steps[i + 1]["assert_text"]["selector"],
                             '[data-testid="browser-tab"][data-active="true"][data-phase="ready"]')

    def test_normal_local_anchor_requires_its_real_parent_confirmation_on_each_click(self):
        steps = case("008")["steps"]
        clicks = [i for i, s in enumerate(steps) if "click_in_frame" in s]
        self.assertEqual(len(clicks), 2)
        for i in clicks:
            args = steps[i]["click_in_frame"]
            self.assertEqual(args["selector"], 'a[href="https://example.invalid/external"]')
            self.assertEqual(args["point"], {"x": 200, "y": 107})
            self.assertEqual(args["frame"], '[data-testid="html-frame"]')
            self.assertEqual(args["macos_point"], {"x": 160, "y": 107})
            self.assertEqual(args["windows_point"], {"x": 180, "y": 124})
            self.assertEqual(steps[i + 1], {"wait_for": '[data-testid="html-external-dialog"]'})

    def test_site_info_waits_for_the_original_committed_origin_before_asserting_it(self):
        for number in ("056", "069", "072"):
            z = case(number)
            source = '[data-testid="browser-site-origin"]'
            expected = "${fixture.browser_site_origin}"
            results = set().union(*(r["results"] for r in z["verification"]["requirements"]))
            matches = [i for i, step in enumerate(z["steps"]) if step.get("assert_attribute", {}).get("selector") == source]
            self.assertTrue(matches)
            for i in matches:
                self.assertEqual(z["steps"][i]["assert_attribute"], {"selector": source, "name": "data-origin", "equals": expected})
                self.assertEqual(z["steps"][i - 1], {"wait_for": source + '[data-origin="' + expected + '"]'})
                self.assertIn(i + 1, results)

    def test_route_disclosure_supports_both_visible_label_and_keyboard_close(self):
        z = case("042")
        steps = z["steps"]
        opened = steps.index({"click": '[data-testid="browser-route-rules-label"]'})
        closed = steps.index({"press": {"selector": '[data-testid="browser-route-rules"] > summary', "key": "Enter"}})
        self.assertLess(opened, closed)
        self.assertEqual(steps[closed - 1]["assert_count"]["equal"], 1)
        self.assertEqual(steps[closed + 1:closed + 3], [
            {"wait_for": '[data-testid="browser-route-rules"]:not([open]) > summary'},
            {"assert_not_visible": '[data-testid="browser-route-pattern"]'},
        ])
        self.assertIn(closed + 3, z["verification"]["requirements"][0]["results"])

    def test_cancelled_global_route_requires_a_second_visible_review_before_commit(self):
        data = case("006")
        steps = data["steps"]
        toggle = '[data-testid="app-proxy-enabled"]'
        cancel = steps.index({"click": '[data-testid="browser-leave-cancel"]'})
        feedback = steps.index({"assert_visible": '[data-testid="app-proxy-feedback"][role="status"][data-reason="cancelled"]'})
        second = steps.index({"click": toggle}, feedback)
        confirm = steps.index({"click": '[data-testid="browser-leave-confirm"]'}, second)
        self.assertIn({"assert_attribute": {"selector": toggle, "name": "aria-checked", "equals": "false"}}, steps[cancel:feedback])
        self.assertIn({"assert_visible": '[data-testid="browser-leave-reload-count"]'}, steps[second:confirm])
        self.assertTrue(any("assert_site_quiescent" in step for step in steps[confirm:]))
        evidence = next(r for r in data["verification"]["requirements"] if r["id"] == "R-CANCEL-REVIEW")
        self.assertIn(feedback + 1, evidence["results"])

    def test_invalid_global_host_does_not_replace_the_original_fixture_after_completion(self):
        host = '[data-search-id="app-proxy"] input[aria-label="Proxy host"]'
        previous = {"assert_attribute": {"selector": host, "name": "value", "equals": "127.0.0.1"}}
        for number, requirement in (("019", "V-HOST"), ("046", "R-HOST")):
            with self.subTest(case=number):
                data = case(number)
                steps = data["steps"]
                invalid = steps.index({"fill": {"selector": host, "value": "not a hostname"}})
                commit = steps.index({"press": {"selector": host, "key": "Tab"}}, invalid)
                before = steps.index(previous)
                after = steps.index(previous, commit)
                error = steps.index({"assert_visible": '[data-testid="app-proxy-host-error"][role="alert"]'}, after)
                self.assertLess(before, invalid)
                evidence = next(r for r in data["verification"]["requirements"] if r["id"] == requirement)
                self.assertTrue({before + 1, after + 1, error + 1}.issubset(evidence["results"]))

    def test_real_cookie_checks_bookend_restart_and_do_not_infer_profile_persistence_from_chrome(self):
        data = case("010")
        steps = data["steps"]
        restart = next(i for i, row in enumerate(steps) if "native_restart_app" in row)
        scope = {"assert_attribute": {"selector": '[data-testid="browser-site-origin"]', "name": "data-private-mode", "equals": "false"}}
        origin = {"assert_attribute": {"selector": '[data-testid="browser-site-origin"]', "name": "data-origin", "equals": "${fixture.browser_site_origin}"}}
        before, after = (i for i, row in enumerate(steps) if row == scope)
        self.assertLess(before, restart)
        self.assertGreater(after, restart)
        for pos in [before, after]:
            self.assertEqual(steps[pos - 1], origin)
        events = [i for i, row in enumerate(steps) if row.get("assert_site_requests", {}).get("path") == "/cookie/check"
                  and row["assert_site_requests"].get("persist") is True]
        self.assertTrue(any(i < before for i in events))
        self.assertTrue(any(i > after and steps[i]["assert_site_requests"].get("session") is False for i in events))

    def test_download_owners_are_distinct_on_both_round_trips_before_real_artifact_checks(self):
        data = case("007")
        steps = data["steps"]
        lanes = [(i, row["switch_window"]["selector"]) for i, row in enumerate(steps) if "switch_window" in row]
        main = '[data-testid="browser-workspace"][data-window-kind="main"]'
        detached = '[data-testid="browser-workspace"][data-window-kind="detached"]'
        self.assertEqual([lane for _, lane in lanes], ['[data-testid="browser-window"]', main] * 2)
        for index, (at, _lane) in enumerate(lanes):
            self.assertEqual(steps[at + 1], {"assert_visible": detached if index % 2 == 0 else main})
        self.assertTrue(any("download-qa.bin" == row.get("assert_text", {}).get("contains") for row in steps[lanes[1][0]:lanes[2][0]]))
        self.assertTrue(any(row.get("assert_browser_download", {}).get("absent") for row in steps[lanes[2][0]:lanes[3][0]]))
