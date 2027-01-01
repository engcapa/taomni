"""A signed native Mail case must reach quick connect through the user's actual menu."""
from pathlib import Path
import unittest

import yaml
from qa_ui_auto.behavior_contract import validate_contract

CASES = Path(__file__).resolve().parents[4] / 'qa-ui-auto-tests/cases'


class SignedMailEntry(unittest.TestCase):
    def test_installed_mail_uses_the_host_menu_then_preserves_reader_observers(self):
        case = yaml.safe_load(next(CASES.glob('TC-BROWSER-012-*.testcase.yaml')).read_text(encoding='utf-8'))
        self.assertEqual(validate_contract(case), [])
        self.assertEqual(case['modes'], ['native'])
        self.assertIn('module_signed_mail_archive', case['fixtures'])
        steps = case['steps']; query = '[data-testid="qc-input"]'
        show = {'activate_app_menu': {'submenu': 'view', 'item': 'toggle-quick-connect', 'macos_action': 'toggle-quick-connect'}}
        self.assertIn(show, steps)
        i = steps.index(show)
        self.assertEqual(steps[i-2:i], [{'click': '[data-testid="nav-mode-home"]'}, {'assert_not_visible': query}])
        self.assertEqual(steps[i+1:i+4], [{'wait_for': query}, {'fill': {'selector': query, 'value': '${fixture.mail_quick_connect}'}}, {'click': '[data-testid="qc-submit"]'}])
        self.assertIn({'wait_for': '[data-testid="module-action-disable-mail"]'}, steps[:i])
        self.assertTrue(any('mail_server_deliver' in x for x in steps[i:]))
        self.assertFalse(any('set_localstorage' in x or 'eval' in x for x in steps))
        self.assertIn('native', case['verification'])

    def test_multipart_reader_remains_passive_in_both_real_modes(self):
        case = yaml.safe_load(next(CASES.glob('TC-BROWSER-012-*.testcase.yaml')).read_text(encoding='utf-8'))
        steps = case['steps']
        i = steps.index({'wait_for': '[data-testid="mail-reader-html"]'})
        no_tabs = {'assert_count': {'selector': '[data-testid="browser-tab"]', 'equal': 0}}
        no_workspace = {'assert_not_visible': '[data-testid="browser-workspace"]'}
        self.assertIn('mail-message-row', steps[i - 1]['click'])
        self.assertEqual(steps[i + 1:i + 5], [
            no_tabs, no_workspace, {'click': '[data-testid="mail-body-mode-plain"]'},
            {'wait_for': '[data-testid="mail-reader-text"]'},
        ])
        self.assertEqual(steps[i + 5]['assert_text']['contains'], 'example.test/mail-link')
        self.assertEqual(steps[i + 6:i + 8], [no_tabs, no_workspace])
        self.assertEqual(validate_contract(case), [])

    def test_release_only_for_linux_browser_compatibility(self):
        from types import SimpleNamespace
        from qa_ui_auto.browser_mail import CASE, use_release
        cases = {cid: SimpleNamespace(fixtures=["module_signed_mail_archive"])
                 for cid in [CASE, "TC-MODULES-101", "TC-BV2-LINK-MAIL-001"]}
        cases["other"] = SimpleNamespace(fixtures=[])
        entry = dict(mode="native", platform_key="linux", arch="X64",
                     capabilities=["signed-mail"], selected_ids=[CASE, "other"])
        self.assertTrue(use_release({"entries": [entry]}, cases))
        self.assertFalse(use_release({"entries": [entry], "module_profile": "full"}, cases))
        for change in [dict(platform_key="macos"), dict(arch="ARM64"),
                       dict(selected_ids=["TC-BV2-LINK-MAIL-001"]),
                       dict(selected_ids=[CASE, "TC-BV2-LINK-MAIL-001"]),
                       dict(selected_ids=[CASE, "TC-MODULES-101"]), dict(selected_ids=["other"])]:
            self.assertFalse(use_release({"entries": [entry, dict(entry, **change)]}, cases))

    def test_catalog_discovery_only_for_a_possible_linux_compatibility_exception(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.browser_mail import CASE, use_release

        case = SimpleNamespace(id=CASE, fixtures=["module_signed_mail_archive"])
        linux = dict(mode="native", platform_key="linux", arch="X64",
                     capabilities=["signed-mail"], selected_ids=[CASE])
        with patch("qa_ui_auto.testcase.discover", return_value=[case]) as discover:
            self.assertFalse(use_release({"entries": [dict(linux, capabilities=["release"])]}))
            self.assertFalse(use_release({"entries": [linux], "module_profile": "full"}))
            for change in (dict(platform_key="windows"), dict(platform_key="macos"),
                           dict(arch="ARM64"), dict(mode="browser")):
                self.assertFalse(use_release({"entries": [linux, dict(linux, **change)]}))
            discover.assert_not_called()

            self.assertTrue(use_release({"entries": [linux]}))
            discover.assert_called_once_with(Path("qa-ui-auto-tests/cases"))
            case.fixtures = []
            self.assertFalse(use_release({"entries": [linux]}))
            discover.side_effect = ValueError("invalid catalog")
            with self.assertRaisesRegex(ValueError, "invalid catalog"):
                use_release({"entries": [linux]})

    def test_release_cannot_replace_other_mail_or_accept_changed_assets(self):
        from tempfile import TemporaryDirectory
        import json
        from qa_ui_auto import browser_mail as pin
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "provenance.json").write_text(json.dumps(pin.RECEIPT))
            (root / pin.ARCHIVE).write_bytes(b"changed")
            with self.assertRaisesRegex(RuntimeError, "digest"):
                pin.release_input(root, pin.CASE, pin.PLATFORM)
            for cid, target in [("TC-MODULES-101", pin.PLATFORM), (pin.CASE, "windows-x86_64")]:
                with self.assertRaisesRegex(RuntimeError, "compatibility"):
                    pin.release_input(root, cid, target)

    def test_explicit_local_intel_release_is_bound_to_case_platform_and_exact_pins(self):
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        import json
        import os
        from qa_ui_auto import browser_mail as pin
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "provenance.json").write_text(json.dumps(pin.LOCAL_MACOS_RECEIPT))
            with patch.dict(os.environ, {}, clear=True):
                with self.assertRaisesRegex(RuntimeError, "compatibility"):
                    pin.release_input(root, pin.CASE, pin.LOCAL_MACOS_PLATFORM)
                with patch.dict(os.environ, {"QA_LOCAL_MACOS_RELEASE_MAIL": "1"}):
                    with patch.object(pin, "verify_files") as verify:
                        self.assertTrue(pin.release_input(root, pin.CASE, pin.LOCAL_MACOS_PLATFORM))
                        verify.assert_called_once_with(root, pin.LOCAL_MACOS_RECEIPT, pin.LOCAL_MACOS_SIGNATURE_SHA256)
                        verify.reset_mock()
                        for case, platform in [("TC-MODULES-101", pin.LOCAL_MACOS_PLATFORM),
                                               (pin.CASE, "darwin-aarch64"), (pin.CASE, pin.PLATFORM)]:
                            with self.assertRaisesRegex(RuntimeError, "compatibility"):
                                pin.release_input(root, case, platform)
                        for env in [{"GITHUB_ACTIONS": "true"}, {"RUNNER_ENVIRONMENT": "github-hosted"}]:
                            with patch.dict(os.environ, env), self.assertRaisesRegex(RuntimeError, "compatibility"):
                                pin.release_input(root, pin.CASE, pin.LOCAL_MACOS_PLATFORM)
                        verify.assert_not_called()
                    (root / pin.LOCAL_MACOS_ARCHIVE).write_bytes(b"changed")
                    with self.assertRaisesRegex(RuntimeError, "digest"):
                        pin.release_input(root, pin.CASE, pin.LOCAL_MACOS_PLATFORM)
