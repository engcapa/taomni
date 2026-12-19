import unittest
from unittest.mock import Mock, call, patch

from qa_ui_auto.browser_leave import validate
from qa_ui_auto.browser_windows_input import _activate, _point
from qa_ui_auto.native_extensions import _native_click_in_frame
from qa_ui_auto.steps import StepError


class BrowserInputTests(unittest.TestCase):
    @patch("qa_ui_auto.browser_windows_input.time.sleep")
    def test_foreground_activation_releases_both_queues_before_dispatch(self, _):
        user = Mock()
        user.GetForegroundWindow.side_effect = [30, 30, 10]
        user.GetWindowThreadProcessId.side_effect = lambda hwnd, _: hwnd + 1
        _activate(user, 10, 42)
        user.PeekMessageW.assert_called_once()
        self.assertEqual(user.PeekMessageW.call_args.args[1:], (None, 0, 0, 0))
        calls = [event[0] for event in user.mock_calls]
        self.assertLess(calls.index("PeekMessageW"), calls.index("AttachThreadInput"))
        self.assertEqual(user.AttachThreadInput.call_args_list, [
            call(42, 31, True), call(42, 11, True),
            call(42, 11, False), call(42, 31, False),
        ])
        user.SetForegroundWindow.assert_called_once_with(10)
        user.mouse_event.assert_not_called()

    @patch("qa_ui_auto.browser_windows_input.time.sleep")
    def test_foreground_refusal_aborts_without_pointer_or_keyboard_input(self, _):
        user = Mock()
        user.GetForegroundWindow.return_value = 30
        user.GetWindowThreadProcessId.return_value = 11
        user.AttachThreadInput.return_value = False
        with self.assertRaisesRegex(StepError, "foreground"):
            _activate(user, 10, 42)
        user.mouse_event.assert_not_called()
        user.keybd_event.assert_not_called()

    @patch("platform.system", return_value="Windows")
    @patch("native_pointer.click_viewport_point")
    def test_windows_opaque_frame_uses_the_fixture_relative_link_position(self, click, _):
        ctx = Mock()
        ctx.session.execute.return_value = dict(x=43, y=155, width=700, height=350)
        _native_click_in_frame(ctx, {
            "frame": '[data-testid="html-frame"]', "selector": "a",
            "point": {"x": 210, "y": 120}, "windows_point": {"x": 160, "y": 107},
        })
        click.assert_called_once_with(ctx.session, 203, 262)

    def test_only_single_controlled_prompt_is_accepted(self):
        site = "http://127.0.0.1:9000"
        prompt = dict(intent="exit", sources=[site, site], count=1, other=False,
                      enabled=True, generic="true")
        validate(prompt, "exit", site)
        for override in (dict(sources=[]), dict(sources=[site, site + "1"]),
                         dict(count=2), dict(intent="switch"), dict(generic="false"),
                         dict(other=True), dict(enabled=False)):
            with self.subTest(override=override), self.assertRaises(StepError):
                validate({**prompt, **override}, "exit", site)

    def test_child_point_respects_scale_and_client_bounds(self):
        viewport = dict(width=1000, height=600)
        slot = dict(x=250, y=50)
        self.assertEqual(_point(slot, viewport, dict(x=30, y=50), 1500, 900), (420, 150))
        with self.assertRaises(StepError):
            _point(slot, viewport, dict(x=750, y=1), 1500, 900)


class CompleteRouteTests(unittest.TestCase):
    def setUp(self):
        self.state = dict(warning=False, editing=False, ready=True, mode="custom", focused=True)
        self.ctx = Mock()
        self.ctx.session.execute.return_value = self.state

    @patch("qa_ui_auto.browser_leave.platform.system", return_value="Windows")
    @patch("qa_ui_auto.browser_leave.confirm_leave")
    def test_webview2_still_requires_leave_before_a_complete_switch(self, confirm, _):
        from qa_ui_auto.browser_leave import complete_route
        complete_route(self.ctx, "custom")
        confirm.assert_called_once_with(self.ctx, "switch")

    @patch("qa_ui_auto.browser_leave.platform.system", return_value="Darwin")
    @patch("qa_ui_auto.browser_leave.confirm_leave")
    def test_wkwebview_requires_leave_before_changing_a_loaded_route(self, confirm, _):
        from qa_ui_auto.browser_leave import complete_route
        for mode in ("custom", "app"):
            self.state["mode"] = mode
            complete_route(self.ctx, mode)
        self.assertEqual(confirm.call_args_list, [call(self.ctx, "switch")] * 2)

    @patch("qa_ui_auto.browser_leave.platform.system", return_value="Darwin")
    @patch("qa_ui_auto.browser_leave.confirm_leave")
    @patch("qa_ui_auto.browser_leave.time.sleep")
    def test_reacquires_only_the_current_macos_window_after_the_rebuild(self, _, confirm, __):
        from qa_ui_auto.browser_leave import complete_route
        session = self.ctx.session
        session.execute.side_effect = [dict(self.state, focused=False)] * 2 + [self.state]
        session.endpoint.return_value = "/session/qa/window"
        session.request.return_value = "settings-owner"
        complete_route(self.ctx, "custom")
        confirm.assert_called_once_with(self.ctx, "switch")
        self.assertEqual(session.request.call_args_list, [
            call("GET", "/session/qa/window"),
            call("POST", "/session/qa/window", {"handle": "settings-owner"}),
        ])

    @patch("qa_ui_auto.browser_leave.platform.system", return_value="Linux")
    @patch("qa_ui_auto.browser_leave.controlled_origin")
    @patch("qa_ui_auto.browser_leave.time.sleep")
    def test_live_store_switch_waits_for_the_expected_mode_and_rejects_warnings(self, _, origin, __):
        from qa_ui_auto.browser_leave import complete_route
        self.ctx.session.execute.side_effect = [
            dict(self.state, editing=True), dict(self.state, ready=False),
            dict(self.state, mode="app"), self.state, dict(self.state, warning=True)
        ]
        complete_route(self.ctx, "custom")
        origin.assert_called_once_with(self.ctx)
        self.assertEqual(self.ctx.session.execute.call_count, 4)
        self.ctx.session.click.assert_not_called()
        with self.assertRaisesRegex(StepError, "destructive warning"):
            complete_route(self.ctx, "custom")
