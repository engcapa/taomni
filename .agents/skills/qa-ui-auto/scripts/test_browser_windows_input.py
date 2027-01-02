import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, call, patch

from qa_ui_auto.browser_leave import validate
from qa_ui_auto.browser_windows_input import _activate, _point
from qa_ui_auto.native_click import native_click
from qa_ui_auto.native_extensions import _native_click_in_frame
from qa_ui_auto.steps import StepError


class BrowserInputTests(unittest.TestCase):
    @patch("platform.system", return_value="Windows")
    @patch("native_pointer_buttons._native_window", return_value={"title": "QA Settings"})
    @patch("qa_ui_auto.browser_windows_input.window_api")
    @patch("qa_ui_auto.browser_windows_input._window", return_value=(10, 100))
    def test_owned_shell_is_foreground_before_the_one_webdriver_click(self, window, api, title, _):
        ctx = Mock()
        args = {"selector": "#open", "activate_windows": True}
        user = api.return_value
        user.GetForegroundWindow.return_value = 10
        ctx.session.click.side_effect = lambda _: user.GetForegroundWindow.assert_called_once_with()
        native_click(ctx, args)
        title.assert_called_once_with(ctx.session)
        window.assert_called_once_with(user, ctx.session.application, "QA Settings")
        ctx.session.click.assert_called_once_with("#open")
        user.mouse_event.assert_not_called()
        user.keybd_event.assert_not_called()

    @patch("platform.system", return_value="Windows")
    @patch("native_pointer_buttons._native_window", return_value={"title": "QA Settings"})
    @patch("qa_ui_auto.browser_windows_input.window_api")
    @patch("qa_ui_auto.browser_windows_input._window")
    def test_unverified_or_lost_foreground_stops_before_click(self, window, api, *_):
        ctx = Mock()
        args = {"selector": "#open", "activate_windows": True}
        window.side_effect = [StepError("ambiguous window"), (10, 100)]
        api.return_value.GetForegroundWindow.return_value = 20
        for error in ("ambiguous window", "lost foreground"):
            with self.assertRaisesRegex(StepError, error):
                native_click(ctx, args)
        ctx.session.click.assert_not_called()

    @patch("qa_ui_auto.browser_windows_input.activate_qa_window")
    def test_activation_is_opt_in_and_windows_only(self, activate):
        ctx = Mock()
        for system in ("Darwin", "Linux", "Windows"):
            with patch("platform.system", return_value=system):
                native_click(ctx, {"selector": "#open", "activate_windows": system != "Windows"})
        with self.assertRaisesRegex(StepError, "boolean"):
            native_click(ctx, {"selector": "#open", "activate_windows": "false"})
        activate.assert_not_called()
        self.assertEqual(ctx.session.click.call_args_list, [call("#open")] * 3)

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
        with TemporaryDirectory() as directory:
            ctx = Mock(case_dir=Path(directory))
            ctx.session.execute.return_value = dict(x=203, y=262, hit=True, sandbox="allow-scripts",
                                                    src="private-preview", viewport=dict(width=900, height=570))
            _native_click_in_frame(ctx, {
                "frame": '[data-testid="html-frame"]', "selector": "a",
                "point": {"x": 210, "y": 120}, "windows_point": {"x": 160, "y": 107},
            })
            self.assertEqual(ctx.session.execute.call_count, 2)
            for invocation in ctx.session.execute.call_args_list:
                expression = invocation.args[0]
                self.assertIn("r.left+160*r.width/frame.offsetWidth", expression)
                self.assertIn("r.top+107*r.height/frame.offsetHeight", expression)
                self.assertIn("elementFromPoint", expression)
            click.assert_called_once_with(ctx.session, 203, 262)
            data = (ctx.case_dir / "html-preview-observations.jsonl").read_text(encoding="utf8")
            self.assertNotIn("private-preview", data)
            self.assertTrue(json.loads(data)["dispatched"])

    @patch("platform.system", return_value="Windows")
    @patch("native_pointer.click_viewport_point")
    def test_html_frame_is_rechecked_and_hit_tested_before_windows_input(self, click, _):
        point = dict(x=203, y=262, width=700, height=350, hit=True, sandbox="allow-scripts",
                     src="private-preview", viewport=dict(width=900, height=570))
        for second, reason in [
            (dict(point, hit=False), "frame changed"),
            (dict(point, src="different-preview"), "frame changed"),
            (dict(point, x=208), "geometry is unstable"),
            (dict(point, sandbox=""), "frame changed"),
        ]:
            with self.subTest(change=reason), TemporaryDirectory() as directory:
                ctx = Mock(case_dir=Path(directory))
                ctx.session.execute.side_effect = [point, second]
                with self.assertRaisesRegex(StepError, reason):
                    _native_click_in_frame(ctx, {
                        "frame": '[data-testid="html-frame"]', "selector": "a#external-public",
                        "point": {"x": 160, "y": 107},
                    })
                click.assert_not_called()
                data = (ctx.case_dir / "html-preview-observations.jsonl").read_text(encoding="utf8")
                self.assertNotIn("private-preview", data)
                self.assertFalse(json.loads(data)["dispatched"])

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
    @patch("qa_ui_auto.browser_wk_route_review._observed_fixture", return_value="observe")
    @patch("qa_ui_auto.browser_leave.time.sleep")
    def test_reacquires_only_the_current_macos_window_after_the_rebuild(self, _, fixture, __):
        from qa_ui_auto.browser_leave import complete_route
        from qa_ui_auto.browser_wk_route_review import _REQUIRED
        session = self.ctx.session
        shown = dict.fromkeys(_REQUIRED, True)
        shown.update(state="shown", presentation="42")
        for mode in ("custom", "app"):
            session.reset_mock()
            settled = dict(self.state, mode=mode)
            session.execute.side_effect = [shown, dict(settled, focused=False), settled]
            session.endpoint.return_value = "/session/qa/window"
            session.request.return_value = "settings-owner"
            complete_route(self.ctx, mode)
            fixture.assert_called_with(self.ctx, mode)
            session.click.assert_called_once_with('[data-testid="browser-leave-dialog"][open] '
                                                  '[data-testid="browser-leave-confirm"][data-presentation="42"]')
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
