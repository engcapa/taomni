"""Dispatch through the menu belonging to the active runtime."""
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto import native_steps, steps


class AppMenuActivationTests(unittest.TestCase):
    args = {"submenu": "tools", "item": "browser", "macos_action": "browser"}

    @patch("platform.system", return_value="Darwin")
    @patch("qa_ui_auto.native_app_menu.native_menu")
    def test_mac_uses_appkit_once_even_if_delivery_is_uncertain(self, menu, _system):
        ctx = Mock()
        menu.side_effect = TimeoutError()
        with self.assertRaises(TimeoutError):
            native_steps.VERBS["activate_app_menu"](ctx, self.args)
        menu.assert_called_once_with(ctx, {"action": "browser", "enabled": True, "activate": True})

    def test_browser_on_mac_and_native_elsewhere_use_renderer(self):
        for registry, system in [(steps.REGISTRY, "Darwin"), (native_steps.VERBS, "Linux")]:
            calls = []
            def record(name):
                return lambda ctx, value: calls.append((name, value))

            verbs = {name: record(name) for name in ("click", "hover", "wait_for")}
            with patch("platform.system", return_value=system), patch.dict(registry, verbs):
                registry["activate_app_menu"](Mock(), self.args)
            self.assertEqual(calls, [
                ("click", '[data-testid="app-main-menu"]'),
                ("hover", '[data-testid="context-menu-item-tools"]'),
                ("wait_for", '[data-testid="context-menu-item-browser"]'),
                ("click", '[data-testid="context-menu-item-browser"]'),
            ])
