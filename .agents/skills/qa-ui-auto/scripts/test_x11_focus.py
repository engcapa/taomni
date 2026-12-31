"""X11 physical input requires the managed foreground owner and real keyboard focus."""
from __future__ import annotations

import os
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.steps import StepError
from qa_ui_auto.x11_focus import activate, active_id


STACKING_MISSING = "_NET_CLIENT_LIST_STACKING:  not found."
STACKING = "_NET_CLIENT_LIST_STACKING(WINDOW): window id # "
CLIENTS = "_NET_CLIENT_LIST(WINDOW): window id # "
ACTIVE = "_NET_ACTIVE_WINDOW(WINDOW): window id # "
PID = '_NET_WM_PID(CARDINAL) = '
APP = Path(sys.executable)
IDENTITY = 'WM_CLASS(STRING) = "Taomni QA"\n' + PID + str(os.getpid())
MANAGED = CLIENTS + "0xb, 0x200003, 0xc"
FRONT = ACTIVE + "0x200003, 0x0"
FOCUS = "2097155"


def observation() -> list[str]:
    return [
        STACKING_MISSING, MANAGED, FRONT, IDENTITY, FRONT,
        "", FOCUS, MANAGED, FRONT, IDENTITY,
    ]


@unittest.skipUnless(sys.platform.startswith("linux"), "requires Linux process identity")
class ForegroundTests(unittest.TestCase):
    def test_xfwm_can_report_an_active_window_without_a_stacking_property(self):
        read = Mock(side_effect=observation())
        self.assertEqual(activate(APP, read), ("0x200003", IDENTITY))
        calls = [entry.args[0] for entry in read.call_args_list]
        self.assertEqual(calls.count(["xprop", "-root", "_NET_CLIENT_LIST"]), 2)
        self.assertEqual(calls.count(["xdotool", "windowfocus", "--sync", "0x200003"]), 1)
        self.assertEqual(calls.count(["xdotool", "getwindowfocus"]), 1)
        self.assertFalse(any(cmd[0] == "wmctrl" for cmd in calls))
        self.assertEqual([cmd[2] for cmd in calls if cmd[:2] == ["xprop", "-id"]], ["0x200003"] * 2)

    def test_no_blind_retry_on_empty_malformed_or_inaccessible_stack(self):
        for sample in (STACKING, "denied", CLIENTS + "0x200003", STACKING + "0xaf / 0x1",
                       STACKING_MISSING + " (other output)", StepError("xprop failed")):
            command = Mock(side_effect=[sample])
            with self.subTest(sample=sample), self.assertRaises(StepError):
                activate(APP, command)
            self.assertEqual(command.call_count, 1)

    def test_deny_unknown_managed_window_or_unproved_owner_before_focus(self):
        for index, sample in (
            (1, CLIENTS + "0x1"), (1, MANAGED + ", 0x0200003"),
            (1, "_NET_CLIENT_LIST: not found."), (2, ACTIVE + "0x0"),
            (2, ACTIVE + "0xb, 0x200003"), (2, ACTIVE + "0x200003, 0x0, 0x0"),
            (2, "_NET_ACTIVE_WINDOW:  not found."), (3, "Taomni QA"), (3, IDENTITY + "0"),
            (3, "WM_CLASS(STRING) = " + PID + str(os.getpid())), (3, IDENTITY + "\n" + IDENTITY),
            (3, StepError("gone")), (4, ACTIVE + "0xb"),
        ):
            rows = observation()
            rows[index] = sample
            command = Mock(side_effect=rows)
            with self.subTest(index=index, sample=sample), self.assertRaises(StepError):
                activate(APP, command)
            self.assertTrue(all(c.args[0][0] == "xprop" for c in command.call_args_list))

    def test_reject_another_executable_even_when_named_taomni(self):
        with self.assertRaisesRegex(StepError, "no window belongs"):
            activate(APP.parent / "other" / APP.name, Mock(side_effect=observation()))

    def test_recheck_live_pid_and_ownership_after_focus(self):
        for index, sample in (
            (6, "11"), (6, "bad focus"), (7, CLIENTS + "0xb"),
            (8, ACTIVE + "0xc"), (9, "WM_CLASS(STRING) = Taomni"), (9, StepError("closed")),
        ):
            rows = observation()
            rows[index] = sample
            with self.subTest(index=index, sample=sample), self.assertRaises(StepError):
                activate(APP, Mock(side_effect=rows))

    def test_reject_reused_window_with_same_executable_but_another_pid(self):
        rows = observation()
        rows[-1] = PID + str(os.getpid() + 1)
        with patch.object(Path, "resolve", return_value=APP), self.assertRaisesRegex(
            StepError, "owner changed",
        ):
            activate(APP, Mock(side_effect=rows))

    def test_normal_stacking_can_activate_and_verify_the_original_window(self):
        command = Mock(side_effect=[
            STACKING + "0x200003", IDENTITY, ACTIVE + "0xb", "", FRONT, "", FOCUS,
        ])
        self.assertEqual(activate(APP, command), ("0x200003", IDENTITY))
        self.assertIn(["wmctrl", "-ia", "0x200003"], [c.args[0] for c in command.call_args_list])

    def test_ambiguous_or_invalid_active_property_is_not_an_xid(self):
        for raw in ("0x123xyz", "0x200003, 0x1", "0x100000000", "", "0x200003 trailing"):
            with self.subTest(raw=raw), self.assertRaises(StepError):
                active_id(Mock(return_value=ACTIVE + raw))


if __name__ == "__main__":
    unittest.main()
