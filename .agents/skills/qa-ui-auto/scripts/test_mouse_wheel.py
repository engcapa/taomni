"""mouse_wheel verb contracts; never launches a browser or native UI."""
from __future__ import annotations

from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto import mouse_wheel
from qa_ui_auto.steps import StepError


class MouseWheelContracts(unittest.TestCase):
    def test_bad_inputs_are_rejected(self):
        for args in [
            None,
            {},
            {"selector": "", "deltaY": 100},
            {"selector": "#canvas"},
            {"selector": "#canvas", "deltaY": 0},
            {"selector": "#canvas", "deltaX": 0, "deltaY": 0},
            {"selector": "#canvas", "deltaY": True},
            {"selector": "#canvas", "deltaY": 1201},
            {"selector": "#canvas", "deltaY": 1.5},
            {"selector": "#canvas", "deltaY": 100, "extra": 1},
        ]:
            with self.assertRaises(StepError):
                mouse_wheel.validate(args)

    def test_browser_wheel_hovers_target_and_sends_wheel(self):
        ctx = SimpleNamespace(page=Mock(), dry_run=False)
        mouse_wheel.browser(ctx, {"selector": "#canvas", "deltaY": 100})
        ctx.page.locator.assert_called_once_with("#canvas")
        ctx.page.locator.return_value.first.hover.assert_called_once_with()
        ctx.page.mouse.wheel.assert_called_once_with(0, 100)
        ctx.page.evaluate.assert_not_called()

    def test_browser_dry_run_does_not_touch_the_page(self):
        ctx = SimpleNamespace(page=Mock(), dry_run=True)
        mouse_wheel.browser(ctx, {"selector": "#canvas", "deltaY": 100})
        ctx.page.locator.assert_not_called()

    def test_native_wheel_uses_w3c_wheel_source_at_hit_tested_point(self):
        ctx = SimpleNamespace(dry_run=False, session=Mock())
        ctx.session.find.return_value = "canvas"
        ctx.session.endpoint.return_value = "/session/id/actions"
        with patch("native_pointer.prepare_pointer_target", return_value={"x": 300, "y": 200}):
            mouse_wheel.native(ctx, {"selector": "#canvas", "deltaX": 50, "deltaY": 100})
        body = ctx.session.request.call_args.args[2]
        self.assertEqual(body["actions"][0]["type"], "wheel")
        action = body["actions"][0]["actions"][0]
        self.assertEqual((action["x"], action["y"], action["deltaX"], action["deltaY"]), (300, 200, 50, 100))
        self.assertEqual(action["origin"], "viewport")


if __name__ == "__main__":
    unittest.main()
