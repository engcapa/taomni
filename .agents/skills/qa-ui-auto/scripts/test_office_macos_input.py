"""Native Craft input sequencing and visible PDF submenu selection."""
import unittest
from unittest.mock import Mock, call, patch

from qa_ui_auto import craft_canvas_input, office_macos, fill_paste
from qa_ui_auto.steps import StepError


class MacOfficeInputTests(unittest.TestCase):
    def test_deckcraft_targets_new_slide_before_the_single_edit_click(self):
        with patch.object(office_macos, "OfficeWindow") as factory:
            office_macos.edit(Mock(), "deckcraft")
            self.assertEqual(factory.return_value.input.call_args_list, [
                call(196, 96, "hover"), call(196, 96),
            ])

    def test_paste_settles_after_os_delivery(self):
        with (patch("qa_ui_auto.host_clipboard.set_text"),
              patch("qa_ui_auto.host_clipboard.get_text", return_value="键盘"),
              patch("qa_ui_auto.native_paste.run", return_value="sent") as paste,
              patch.object(craft_canvas_input.platform, "system", return_value="Darwin"),
              patch.object(craft_canvas_input.time, "sleep") as sleep):
            events = Mock()
            events.attach_mock(paste, "paste")
            events.attach_mock(sleep, "sleep")
            ctx = object()
            self.assertEqual(craft_canvas_input.paste(ctx, "键盘"), "sent")
            self.assertEqual(events.mock_calls, [
                call.paste(ctx, {"selector": craft_canvas_input.SELECTOR}), call.sleep(0.3)
            ])

    def test_hover_repeats_on_parent_until_child_is_visible(self):
        window = Mock()
        window.label.side_effect = [StepError("not visible"), (203, 116)]
        self.assertEqual(office_macos._pdf_submenu(window, (40, 90), "pages", "Pages"), (203, 116))
        self.assertEqual(window.input.call_args_list, [call(40, 90, "hover"), call(44, 90, "hover")])
        region = window.label.call_args.args[2]
        self.assertFalse(region(20, 90))
        self.assertFalse(region(205, 24))
        self.assertTrue(region(203, 116))

    def test_missing_child_never_clicks(self):
        window = Mock()
        window.label.side_effect = StepError("no matching submenu")
        with self.assertRaisesRegex(StepError, "no matching submenu"):
            office_macos._pdf_submenu(window, (200, 140), "insert", "Insert blank page")
        self.assertEqual(window.input.call_count, 3)
        self.assertTrue(all(c.args[2] == "hover" for c in window.input.call_args_list))


    def test_form_paste_waits_before_switching_fields(self):
        session = Mock()
        session.execute.side_effect = ["", "payload\n"]
        with patch.object(fill_paste.time, "sleep") as sleep:
            fill_paste._wait_for_form_paste(session, "#signature", "payload\r\n")
            sleep.assert_called_once_with(.05)
        self.assertEqual(session.execute.call_count, 2)

    def test_form_paste_never_replays_missing_input(self):
        session = Mock()
        session.execute.return_value = ""
        with (patch.object(fill_paste.time, "monotonic", side_effect=[0, 6]),
              self.assertRaisesRegex(StepError, "OS Paste did not reach")):
            fill_paste._wait_for_form_paste(session, "#archive", "path")
        session.execute.assert_called_once()

    def test_pdf_targets_visible_insert_item_before_one_click(self):
        with (patch.object(office_macos, "OfficeWindow") as factory,
              patch.object(craft_canvas_input, "paste"),
              patch.object(office_macos.time, "sleep")):
            window = factory.return_value
            window.box = {"w": 800, "h": 600}
            window.label.side_effect = [(50, 80), (210, 120), (400, 158)]
            office_macos.insert_page(Mock())
            self.assertEqual(window.input.call_args_list[-2:], [
                call(400, 158, "hover"), call(400, 158)
            ])
