"""Check setup/lock priority and promptly recognize an already-ready page."""
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from qa_ui_auto.steps import StepError
from qa_ui_auto.steps.app_specific import step_vault_first_run, step_vault_setup_from_settings


class BrowserVaultFirstRunTests(unittest.TestCase):
    def context(self, *, setup=False, locked=False, ready=False):
        page = Mock()
        nodes = {}
        for name, visible in (("vault-setup-dialog", setup), ("vault-unlock-dialog", locked), ("welcome-panel", ready)):
            node = nodes[name] = Mock()
            node.count.return_value = int(visible)
            node.first.is_visible.return_value = visible
        page.locator.side_effect = lambda selector: next(node for name, node in nodes.items() if name in selector)
        return SimpleNamespace(page=page, dry_run=False), nodes

    def test_ready_page_does_not_wait_for_an_absent_setup_dialog(self):
        ctx, nodes = self.context(ready=True)
        step_vault_first_run(ctx, "qa-password")
        ctx.page.wait_for_selector.assert_called_once()
        nodes["vault-setup-dialog"].wait_for.assert_not_called()
        nodes["vault-setup-dialog"].locator.assert_not_called()

    def test_visible_setup_uses_real_fields_even_with_a_page_behind_it(self):
        ctx, nodes = self.context(setup=True, ready=True)
        step_vault_first_run(ctx, "qa-password")
        setup = nodes["vault-setup-dialog"]
        self.assertEqual([call.args[0] for call in setup.locator.call_args_list], [
            "[data-testid='vault-setup-pw1']", "[data-testid='vault-setup-pw2']", "[data-testid='vault-setup-confirm']",
        ])
        self.assertEqual(setup.locator.return_value.fill.call_count, 2)
        setup.locator.return_value.click.assert_called_once_with()
        setup.wait_for.assert_called_once_with(state="hidden", timeout=30_000)

    def test_locked_dialog_cannot_be_hidden_by_the_ready_page(self):
        ctx, nodes = self.context(locked=True, ready=True)
        with self.assertRaisesRegex(StepError, "LOCKED with an unknown master password"):
            step_vault_first_run(ctx, "not-a-guessed-password")
        nodes["vault-unlock-dialog"].locator.assert_not_called()

    def test_startup_timeout_remains_a_failure(self):
        ctx, _ = self.context()
        ctx.page.wait_for_selector.side_effect = TimeoutError("no app")
        with self.assertRaisesRegex(StepError, "neither vault dialog nor welcome-panel"):
            step_vault_first_run(ctx, "qa-password")

    def test_hidden_or_disappearing_ready_page_is_not_a_success(self):
        ctx, nodes = self.context(ready=True)
        nodes["welcome-panel"].first.is_visible.return_value = False
        with self.assertRaisesRegex(StepError, "neither vault dialog nor welcome-panel"):
            step_vault_first_run(ctx, "qa-password")

    def settings_context(self, **options):
        ctx, nodes = self.context(ready=True, **options)
        for name in ("ribbon-settings", "settings-search-input", "vault-init-button", "vault-lock-button", "nav-mode-home"):
            nodes[name] = Mock()
        return ctx, nodes

    def test_settings_setup_uses_the_master_password_dialog_and_checks_lock_action(self):
        ctx, nodes = self.settings_context()

        def start(**kwargs):
            nodes["vault-setup-dialog"].count.return_value = 1
            nodes["vault-setup-dialog"].first.is_visible.return_value = True

        nodes["vault-init-button"].click.side_effect = start
        step_vault_setup_from_settings(ctx, "qa-password")
        nodes["ribbon-settings"].click.assert_called_once_with()
        nodes["settings-search-input"].fill.assert_called_once_with("vault")
        nodes["vault-init-button"].click.assert_called_once()
        nodes["vault-setup-dialog"].wait_for.assert_any_call(state="visible", timeout=10_000)
        nodes["vault-setup-dialog"].wait_for.assert_any_call(state="hidden", timeout=30_000)
        fields = nodes["vault-setup-dialog"].locator.return_value
        self.assertEqual([c.args for c in fields.fill.call_args_list], [("qa-password",)] * 2)
        fields.click.assert_called_once_with()
        nodes["vault-lock-button"].wait_for.assert_called_once_with(state="visible", timeout=10_000)
        nodes["vault-lock-button"].click.assert_not_called()
        nodes["nav-mode-home"].click.assert_called_once_with()
        self.assertEqual(nodes["welcome-panel"].wait_for.call_count, 2)

    def test_settings_setup_does_not_enter_a_password_into_a_locked_profile(self):
        ctx, nodes = self.settings_context(locked=True)
        with self.assertRaisesRegex(StepError, "locked profile"):
            step_vault_setup_from_settings(ctx, "qa-password")
        nodes["ribbon-settings"].click.assert_not_called()
        nodes["vault-unlock-dialog"].locator.assert_not_called()

    def test_settings_setup_requires_both_the_dialog_and_the_unlocked_result(self):
        for missing in ("vault-setup-dialog", "vault-lock-button"):
            with self.subTest(missing=missing):
                ctx, nodes = self.settings_context(setup=True)
                nodes[missing].wait_for.side_effect = TimeoutError(missing)
                with self.assertRaisesRegex(TimeoutError, missing):
                    step_vault_setup_from_settings(ctx, "qa-password")
                nodes["nav-mode-home"].click.assert_not_called()

    def test_settings_setup_checks_the_argument_without_touching_the_page_in_dry_run(self):
        ctx, _ = self.settings_context()
        ctx.dry_run = True
        for invalid in ("", "short", None, 12345678):
            with self.assertRaisesRegex(StepError, "disposable QA password"):
                step_vault_setup_from_settings(ctx, invalid)
        step_vault_setup_from_settings(ctx, "qa-password")
        ctx.page.locator.assert_not_called()

    def test_dry_run_does_not_touch_the_page(self):
        ctx, _ = self.context()
        ctx.dry_run = True
        step_vault_first_run(ctx, "qa-password")
        ctx.page.locator.assert_not_called()
        ctx.page.wait_for_selector.assert_not_called()


if __name__ == "__main__":
    unittest.main()
