"""No display or native delivery. Model the private GNOME input boundary."""
from pathlib import Path
from unittest import TestCase
from unittest.mock import Mock, patch

from native_pointer import pointer_button_click
from native_wayland_button import authorize_button, screen_point
from native_webdriver_transport import WebDriverError
from tauri_webdriver import NativeSession


class WaylandButtonTest(TestCase):
    def setUp(self):
        self.frame = dict(x=10, y=20, width=800, height=600)
        self.window = dict(pid=42, focused=True, visible=True, frame=self.frame, title="QA")
        self.req = dict(pid=42, frame=self.frame, title="QA", data_home="/qa", position=[110, 120])

    def test_rescale_and_compositor_recheck(self):
        point = screen_point(dict(width=400, height=300), self.frame, dict(x=50, y=50))
        self.assertEqual(point, dict(x=110, y=120))
        authorize_button(self.req, {}, self.window, [self.window], [110, 120])
        for changes in (dict(pid=41), dict(title="other"), dict(frame={}), dict(data_home="")):
            with self.assertRaises(RuntimeError):
                authorize_button({**self.req, **changes}, {}, self.window, [self.window], [110, 120])
        for actors, pos in (([], [110, 120]), ([dict(pid=7), self.window], [110, 120]),
                            ([self.window], [109, 120])):
            with self.assertRaises(RuntimeError):
                authorize_button(self.req, {}, self.window, actors, pos)
        with self.assertRaises(RuntimeError):
            authorize_button(self.req, {}, dict(self.window, focused=False), [self.window], [110, 120])

    def test_nonleft_click_is_never_replayed_on_ambiguous_result(self):
        for button, expected in ((1, "middle"), (2, "right")):
            session = Mock(application=Path("taomni"), pointer_observations_path=None)
            def command(name, **kw):
                if name == "geometry":
                    return self.window
                if name == "pointer":
                    return [110, 120]
                if name == "owned_button":
                    self.assertEqual(kw["button"], expected)
                    raise WebDriverError("stale after down")
            with patch("native_pointer.platform.system", return_value="Linux"), patch.dict(
                    "os.environ", {"GDK_BACKEND": "wayland", "QA_WAYLAND_INPUT_SOCKET": "/qa/input"}), patch(
                    "native_pointer_buttons._native_window", return_value=dict(title="QA", width=400, height=300)), patch(
                    "native_pointer.prepare_pointer_target", return_value=dict(x=50, y=50)), patch(
                    "qa_ui_auto.wayland.command", side_effect=command) as send:
                with self.assertRaisesRegex(WebDriverError, "after down"):
                    pointer_button_click(session, "#test", button, data_home="/qa",
                                         prepare_target=Mock(), is_stale=lambda _: True)
                self.assertEqual([c.args[0] for c in send.call_args_list],
                                 ["activate", "geometry", "pointer", "owned_button"])
                self.assertEqual(session.last_pointer_click["status"], "failed")

    def test_fill_reuses_the_original_element_and_checks_actual_focus(self):
        session = NativeSession("http://driver.invalid", Path("taomni"))
        session.session_id = "test"
        session.find = Mock(return_value="original")
        session.execute = Mock(return_value=False)
        session.request = Mock(return_value=False)
        session.press_combo = Mock()
        with self.assertRaisesRegex(WebDriverError, "could not receive focus"):
            session.fill("#test", "hello")
        session.find.assert_called_once_with("#test")
        session.press_combo.assert_not_called()
