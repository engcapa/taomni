"""Verify HWND and UI Automation evidence before a native diagnostic choice."""
from __future__ import annotations

import ctypes
import sys
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import native_consent as native
from qa_ui_auto.fixtures.browser_compat import windows_consent as consent
from qa_ui_auto.steps import StepError


class DialogTests(unittest.TestCase):
    bounds = (100, 50, 600, 450)

    def controls(self, *, final=False, route="Direct"):
        def item(text, x, key=""):
            return dict(kind="ControlType.Button" if key else "ControlType.Text", text=text, pid=42,
                        enabled=True, id=key, x=x, y=450 if key else 105)
        text = consent.WARNING if final else "Identity  Default\n" + consent.NORMAL
        result = [item("Confirm unsandboxed diagnostics" if final else "Start Tao Browser", 250),
                  item(text + "\n\nWeb route  " + route + "\n" + consent.ROUTE, 250),
                  item("Cancel", 155, "2")]
        if not final:
            result.append(item("Start with sandbox", 270, "101"))
        result.append(item("Disable sandbox for this session" if final else "Start unsandboxed diagnostics", 475, "102"))
        return result

    def test_each_decision_uses_exact_visible_question_and_correct_client_coordinates(self):
        for action in native.ACTIONS:
            final = action in consent.FINAL
            expected = {"ordinary": 170, "choose-off": 375, "confirm-off": 375}.get(action, 55)
            rows = self.controls(final=final)
            self.assertEqual(consent.point(rows, 42, self.bounds, action, False), (expected, 400))
        rows = self.controls(route="Fixed proxy")
        self.assertEqual(consent.point(rows, 42, self.bounds, "ordinary", True), (170, 400))
        with self.assertRaises(StepError):
            consent.point(rows, 42, self.bounds, "ordinary", False)

    def test_win32_buttons_can_supply_missing_uia_buttons_but_never_text_or_conflicting_actions(self):
        rows = self.controls()
        native_rows = [dict(r, hwnd=idx + 1) for idx, r in enumerate(rows[2:])]
        self.assertEqual(consent.point(rows[:2], 42, self.bounds, "ordinary", False, native_rows), (170, 400))
        combined = [*rows[:2], dict(rows[2], text="&Cancel"), dict(rows[3], x=271), rows[4]]
        self.assertEqual(consent.point(combined, 42, self.bounds, "ordinary", False, native_rows), (170, 400))
        for controls, native_buttons in (
            (rows[:1], native_rows),
            (rows, [*native_rows, native_rows[-1]]),
            (rows, [dict(native_rows[0], x=400)]),
            (rows, [dict(native_rows[1], id="102")]),
            (rows, [dict(native_rows[1], text="Start &unsandboxed diagnostics")]),
            (rows, [dict(native_rows[1], enabled=False)]),
            (rows, [dict(native_rows[1], pid=92)]),
            (rows, [dict(native_rows[1], y=35)]),
            (rows, [dict(native_rows[1], text="Start &&with sandbox")]),
            ([*rows, dict(rows[4], text="Disable sandbox for this session", x=320)], []),
            ([*rows[:4], dict(rows[4], text="Disable sandbox for this session")], []),
        ):
            with self.assertRaises(StepError):
                consent.point(controls, 42, self.bounds, "ordinary", False, native_buttons)

    def test_only_a_visible_enabled_owned_button_with_its_exact_caption_can_supply_a_native_point(self):
        dialog = native.Window(10, 42, "Tao Browser")
        def read(**options):
            gui = Mock()
            process = Mock()
            process.GetWindowThreadProcessId.side_effect = lambda hwnd: (
                17 if hwnd == options.get("wrong_thread") else 2,
                42 if hwnd == 10 else options.get("pid", 42))
            parents = {22: 15, 15: 10, 17: options.get("container_parent", 10)}
            if options.get("parent") == "CtrlNotifySink":
                parents[15] = 17
            gui.GetAncestor.side_effect = lambda hwnd, kind: (
                parents.get(hwnd) if kind == 1 else options.get("root", 10))
            gui.GetForegroundWindow.return_value = options.get("foreground", 10)
            gui.GetClassName.side_effect = lambda hwnd: {
                10: "#32770", 15: options.get("parent", "DirectUIHWND"),
                17: options.get("container", "DirectUIHWND")}.get(hwnd, "Button")
            gui.IsWindowVisible.side_effect = lambda hwnd: hwnd != options.get("hidden")
            gui.IsWindowEnabled.return_value = options.get("enabled", True)
            gui.GetDlgCtrlID.return_value = options.get("control_id", 101)
            gui.GetWindowRect.return_value = (230, 425, 310, 475)
            gui.WindowFromPoint.return_value = options.get("hit", 22)
            gui.EnumChildWindows.side_effect = lambda _, collect, arg: [
                collect(handle, arg) for handle in options.get("handles", [22])]

            def copy(hwnd, message, size, pointer, flag, timeout):
                self.assertEqual((hwnd, message, size, flag, timeout), (22, 0xD, 128, 2, 500))
                label = options.get("label", "Start &with sandbox")
                (ctypes.c_wchar * size).from_address(pointer).value = label
                return 1, len(label)
            gui.SendMessageTimeout.side_effect = copy
            with patch.dict(sys.modules, win32gui=gui, win32process=process):
                return consent.win32_buttons(dialog, inspect_wrappers=options.get("inspect", False))

        self.assertEqual(read(), [dict(self.controls()[3], hwnd=22)])
        self.assertEqual(read(handles=[]), [])
        self.assertEqual(read(inspect=True, control_id=0), [
            dict(self.controls()[3], hwnd=22, wrapper=True, id="0", chain=(15,))])
        sink = dict(inspect=True, control_id=0, parent="CtrlNotifySink")
        self.assertEqual(read(**sink), [
            dict(self.controls()[3], hwnd=22, wrapper=True, id="0", chain=(15, 17))])
        for change in (dict(container="Other"), dict(container="CtrlNotifySink"),
                       dict(container_parent=11), dict(hidden=15), dict(hidden=17),
                       dict(wrong_thread=15), dict(wrong_thread=17), dict(wrong_thread=22)):
            with self.subTest(change=change), self.assertRaises(StepError):
                read(**sink, **change)
        for values in (dict(pid=77), dict(root=11), dict(foreground=11), dict(enabled=False), dict(hit=53),
                       dict(control_id=0), dict(control_id=0, inspect=True, parent="#32770"),
                       dict(label="Other"), dict(control_id=2), dict(handles=[22, 23])):
            with self.subTest(options=values), self.assertRaises(StepError):
                read(**values)

    def test_wrapped_controls_require_one_matching_numeric_action_in_their_own_raw_uia_path(self):
        rows = self.controls()
        button = dict(rows[3], hwnd=22, wrapper=True, id="0")
        leaf = dict(pid=42, id="", native=22)
        action = dict(rows[3], kind="ControlType.Custom", **{"class": "CCPushButton"},
                      native=0, invoke=True, visible=True)
        proof = dict(hwnd=22, attached=True, path=[leaf, action])
        result = consent.bind_wrappers([button], [proof], 42)
        self.assertEqual(result, [dict(rows[3], hwnd=22)])
        self.assertEqual(consent.point(rows[:3], 42, self.bounds, "ordinary", False, result), (170, 400))
        with self.assertRaises(StepError):
            consent.point(rows[:3], 42, self.bounds, "ordinary", False, [button])
        for bad in (
            [], [proof, proof], [dict(proof, hwnd=999)], [dict(proof, attached=False)],
            [dict(proof, path=[dict(leaf, native=278), action])],
            [dict(proof, path=[leaf, action, action])], [dict(proof, path=[leaf])],
            *[[dict(proof, path=[leaf, dict(action, **change)])] for change in (
                dict(id=""), dict(id="102"), dict(pid=99), dict(x=275), dict(visible=False),
                dict(enabled=False), dict(text="test-private-canary"), dict(native=999),
                dict(invoke=False), {"class": "unrecognized"})]
        ):
            with self.subTest(path=bad), self.assertRaises(StepError) as caught:
                consent.bind_wrappers([button], bad, 42)
            self.assertNotIn("test-private-canary", str(caught.exception))

    def test_command_pane_and_private_leaf_must_bind_the_same_action_in_each_prompt(self):
        for requested, index in (("ordinary", 3), ("choose-off", 4), ("confirm-off", 3), ("decline", 2)):
            final = requested in consent.FINAL
            rows = self.controls(final=final)
            command = rows[index]
            wrapped = dict(command, hwnd=22, wrapper=True, id="0", chain=(15, 17))
            leaf = dict(command, id="0", native=22, **{"class": "Button"})
            pane = dict(command, kind="ControlType.Pane", id="CommandButton_" + command["id"],
                        native=0, invoke=True, visible=True, **{"class": "CCPushButton"})
            container = dict(pid=42, id="", native=17)
            proof = dict(hwnd=22, attached=True, path=[leaf, pane, container])
            buttons = consent.bind_wrappers([wrapped], [proof], 42)
            rows[index] = dict(pane, kind="ControlType.Button")
            self.assertEqual(consent.point([*rows, leaf], 42, self.bounds, requested, False, buttons),
                             (command["x"] - 100, 400))
            for invalid in (dict(pane, id="CommandButton_0101"), dict(pane, id="CommandButton_999"),
                            dict(pane, invoke=False), dict(pane, **{"class": "Button"}),
                            dict(pane, native=15), dict(pane, enabled=False)):
                with self.subTest(case=requested, change=invalid), self.assertRaises(StepError):
                    consent.bind_wrappers([wrapped], [dict(proof, path=[leaf, invalid, container])], 42)
            for invalid in (dict(leaf, id="5"), dict(leaf, native=23), dict(leaf, x=leaf["x"]+5),
                            dict(leaf, enabled=False), dict(leaf, **{"class": "Other"})):
                with self.assertRaises(StepError):
                    consent.point([*rows, invalid], 42, self.bounds, requested, False, buttons)
            with self.assertRaises(StepError):
                consent.point([*rows, leaf, leaf], 42, self.bounds, requested, False, buttons)
            with self.assertRaises(StepError):
                consent.bind_wrappers([wrapped], [dict(proof, path=[leaf, pane, dict(container, native=18)])], 42)

    def test_reparenting_during_a_uia_read_is_rejected_before_input(self):
        dialog = native.Window(10, 42, "Tao Browser")
        device = Mock()
        row = dict(self.controls()[3], hwnd=22, wrapper=True, id="0", chain=(15, 17))
        with (patch.dict(consent.os.environ, SystemRoot="C:/Windows"),
              patch.object(consent.subprocess, "CREATE_NO_WINDOW", 0, create=True),
              patch.object(consent.subprocess, "run", return_value=Mock(stdout=b"{}", returncode=0)),
              patch.object(consent, "win32_buttons", side_effect=[[row], [dict(row, chain=(16, 17))]]),
              self.assertRaisesRegex(StepError, "buttons changed")):
            consent.locate(device, dialog, "ordinary", False)
        device.button.assert_not_called()

    def test_untrusted_or_unseen_controls_and_missing_warnings_cannot_authorize(self):
        rows = self.controls(final=True)
        for bad in (rows[:-1], rows + rows[-1:], rows[:1] + rows[2:], rows[1:],
                    [rows[0], dict(rows[1], text=rows[1]["text"].replace("exploit", "")), *rows[2:]],
                    *[rows[:-1] + [dict(rows[-1], **change)] for change in (
                        dict(id="101"), dict(pid=43), dict(x=0), dict(enabled=False), dict(text="OK"))]):
            with self.assertRaises(StepError):
                consent.point(bad, 42, self.bounds, "confirm-off", False)

    def test_visible_grouped_text_still_requires_a_full_heading_warning_and_route(self):
        rows = self.controls()
        body = "\r\n".join(r["text"] for r in rows[:2])
        grouped = [dict(rows[0], text=body), *rows[2:]]
        self.assertEqual(consent.point(grouped, 42, self.bounds, "ordinary", False), (170, 400))
        for original, changed, missing in (("Start Tao Browser", "Start Tao Browser extra", "heading"),
                                            ("Direct", "Blocked", "route"),
                                            ("Diagnostics always", "Diagnostics sometimes", "explanation")):
            bad = [dict(grouped[0], text=body.replace(original, changed)), *grouped[1:]]
            with self.assertRaisesRegex(StepError, missing) as caught:
                consent.point(bad, 42, self.bounds, "ordinary", False)
            self.assertNotIn("Default", str(caught.exception))
