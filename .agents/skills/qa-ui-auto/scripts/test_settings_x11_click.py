"""Exercise the authored native click without contacting any desktop or UI."""
import os
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from native_webdriver_transport import WebDriverError
from qa_ui_auto import settings_x11_click as control
from qa_ui_auto.native_steps import NativeStepContext, run_native_step


class Session:
    def __init__(self):
        self.uses_bridge = False
        self._window_focus = SimpleNamespace(data_home="/run-owned")
        self.window = "original-window"
        self.state = False
        self.pointed = True
        self.enabled = True
        self.valid = True
        self.sent = 0
        self.generic = 0

    def endpoint(self, value):
        return value

    def find(self, selector, *, interactive):
        assert interactive and selector in (control.SWITCH, control.DISCLOSURE)
        return "original-element"

    def request(self, method, path, payload=None):
        if path == "/window":
            return self.window
        origin, _, point, scroll = payload["args"]
        assert method == "POST" and path == "/execute/sync" and origin == {control.ELEMENT: "original-element"}
        if not self.valid:
            return None
        return {"state": self.state, "enabled": self.enabled, "pointed": bool(point) and self.pointed}

    def click(self, selector):
        self.generic += 1
        return f"ordinary {selector}"


class SettingsControlTests(TestCase):
    def execute(self, session, selector, *, prepare=None, deliver=True, platform="Linux", backend="x11"):
        def hover(s, el, *, data_home, allow_alternate, prepare_target, client_coordinates):
            self.assertIs(s, session)
            self.assertFalse(allow_alternate)
            self.assertTrue(client_coordinates)
            self.assertEqual(data_home, "/run-owned")
            if prepare:
                prepare(s)
            return SimpleNamespace(point={"x": 12, "y": 44})

        def send(s, target, button, *, selector, before_press):
            self.assertEqual(button, 0)
            before_press()
            s.sent += 1
            if deliver:
                s.state = not s.state

        ctx = NativeStepContext(session, None, {})
        with patch.dict(os.environ, {"GDK_BACKEND": backend, "DISPLAY": ":isolated"}), \
                patch.object(control.platform, "system", return_value=platform), \
                patch.object(control, "prepare_x11_button_target", side_effect=hover), \
                patch.object(control, "click_x11_button", side_effect=send), \
                patch.object(control, "time", SimpleNamespace(monotonic=iter([0, 4]).__next__, sleep=lambda _: None)):
            return run_native_step(ctx, "click", selector)

    def test_both_controls_change_once_in_either_direction(self):
        for selector in (control.SWITCH, control.DISCLOSURE):
            for before in (False, True):
                s = Session()
                s.state = before
                self.assertIn("observed the original", self.execute(s, selector))
                self.assertEqual((s.sent, s.state, s.generic), (1, not before, 0))

    def test_no_input_if_hover_hits_a_sibling_or_scope_window_or_state_changes(self):
        for key, value in (("pointed", False), ("window", "replacement"), ("valid", False),
                           ("enabled", False), ("state", True)):
            s = Session()
            with self.subTest(key=key), self.assertRaises(WebDriverError):
                self.execute(s, control.SWITCH, prepare=lambda s: setattr(s, key, value))
            self.assertEqual((s.sent, s.generic), (0, 0))

    def test_uncertain_delivery_is_not_retried_or_reported_as_success(self):
        s = Session()
        with self.assertRaisesRegex(WebDriverError, "did not change"):
            self.execute(s, control.DISCLOSURE, deliver=False)
        self.assertEqual((s.sent, s.generic), (1, 0))

    def test_no_alternate_provider_for_other_controls_platforms_or_bridges(self):
        for selector, osname, backend, bridge in [("button", "Linux", "x11", False),
                (control.SWITCH, "Linux", "wayland", False), (control.SWITCH, "Darwin", "", False),
                (control.DISCLOSURE, "Linux", "x11", True)]:
            s = Session()
            s.uses_bridge = bridge
            self.assertIn("ordinary", self.execute(s, selector, platform=osname, backend=backend))
            self.assertEqual((s.sent, s.generic), (0, 1))

    def test_final_os_position_is_checked_after_the_original_dom_confirmation(self):
        from pathlib import Path
        import native_pointer_buttons as buttons
        target = buttons.X11ButtonTarget("0x11", 7, Path("owned"), "/private", "controlled",
            {"x": 319, "y": 111, "width": 1280, "height": 800},
            {"width": 1280, "height": 800}, {"x": 20, "y": 14}, {"x": 20, "y": 14}, True)
        s = SimpleNamespace(session_id="id", pointer_observations_path=None)
        actions = []

        def command(*args):
            actions.append(args[1])
            if args[1] == "getactivewindow":
                return "17"
            if args[1] == "getmouselocation":  # Pointer left the original control after preparation.
                return "X=339\nY=126\n"
            raise AssertionError(f"unexpected input: {args[1]}")

        with patch.object(buttons, "command", side_effect=command), \
                patch.object(buttons, "_owned_window", return_value=("0x11", 7)), \
                patch.object(buttons, "_native_window", return_value=target.viewport), \
                patch.object(buttons, "_geometry", return_value=target.geometry), \
                self.assertRaisesRegex(WebDriverError, "did not reach"):
            buttons.click_x11_button(s, target, 0, selector=control.DISCLOSURE,
                                     before_press=lambda: actions.append("original-dom"))
        self.assertEqual(actions, ["getactivewindow", "original-dom", "getmouselocation"])
