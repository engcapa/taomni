"""The anonymous link command uses one real pointer event with a bounded Shift lifetime."""
import unittest
from types import SimpleNamespace
from unittest.mock import call, patch

from qa_ui_auto import browser_probes as probes


class ShiftClick(unittest.TestCase):
    def test_physical_modifier_lifetime_including_interrupted_click(self):
        ok = SimpleNamespace(returncode=0)
        with patch.object(probes, "_xdotool", side_effect=[ok, TimeoutError(), ok]) as send:
            with self.assertRaises(TimeoutError):
                probes._pointer_click(True)
            self.assertEqual(send.call_args_list, [
                call("keydown", "Shift_L"), call("click", "1"), call("keyup", "Shift_L")])
        with patch.object(probes, "_xdotool", return_value=ok) as send:
            probes._pointer_click(False)
            send.assert_called_once_with("click", "1")

    def test_invalid_modifier_or_stub_input_fails_before_dispatch(self):
        with self.assertRaises(probes.StepError):
            probes.browser_site_click_native(None, {"linux_shift": "true"})
        with self.assertRaises(probes.StepError):
            probes.browser_site_click_browser(None, {"linux_shift": True})
