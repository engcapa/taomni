"""Original X11 client coordinates for a controlled GTK fixture, not a generic input provider."""
import subprocess
import unittest
from unittest.mock import patch

from qa_ui_auto.steps import StepError

HEADER = b'\nxwininfo: Window id: 0x25 "Untitled fixture"\n'
FIELDS = (b'  Absolute upper-left X:  312\n  Absolute upper-left Y:  109\n'
          b'  Relative upper-left X:  1\n  Relative upper-left Y:  28\n'
          b'  Width: 1280\n  Height: 800\n  Border width: 2\n'
          b'  Class: InputOutput\n  Map State: IsViewable\n')


class OwnedClientGeometryTests(unittest.TestCase):
    def test_reparent_offset_is_not_added_to_original_client_origin(self):
        from qa_ui_auto.browser_x11_client_geometry import parse
        self.assertEqual(parse("37", HEADER + FIELDS),
                         {"x": 314, "y": 111, "width": 1280, "height": 800})

    def test_borderless_client_can_have_negative_root_coordinates(self):
        from qa_ui_auto.browser_x11_client_geometry import parse
        sample = FIELDS.replace(b'312', b'-124').replace(b'109', b'-33').replace(b'width: 2\n', b'width: 0\n')
        self.assertEqual(parse("0x25", HEADER + sample),
                         {"x": -124, "y": -33, "width": 1280, "height": 800})

    def test_wrong_window_ambiguous_coordinates_or_unmapped_client_are_rejected(self):
        from qa_ui_auto.browser_x11_client_geometry import parse
        for sample in (HEADER.replace(b'0x25', b'0x26') + FIELDS,
                       HEADER + FIELDS + b'  Absolute upper-left X:  100\n',
                       HEADER + FIELDS.replace(b'Width: 1280', b'Width: 0'),
                       HEADER + FIELDS.replace(b'IsViewable', b'IsUnmapped'),
                       HEADER + FIELDS.replace(b'InputOutput', b'InputOnly'),
                       HEADER + FIELDS.replace(b'Border width: 2', b'Border width: -1'),
                       HEADER + FIELDS.replace(b'Absolute upper-left Y:', b'Unrelated:'),
                       HEADER + FIELDS + b'x'*16384):
            with self.subTest(length=len(sample)), self.assertRaises(StepError):
                parse("37", sample)

    def test_enters_existing_site_click_reader_only_and_requests_original_xid(self):
        from qa_ui_auto import browser_probes as actions
        with patch('qa_ui_auto.browser_x11_client_geometry.subprocess.run',
                   return_value=subprocess.CompletedProcess([], 0, HEADER+FIELDS, b'')) as run:
            self.assertEqual(actions._window_geometry("37")["y"], 111)
        self.assertEqual(run.call_args.args[0], ['xwininfo','-id','0x25','-stats'])
        self.assertEqual(run.call_args.kwargs['env']['LC_ALL'], 'C')

    def test_no_fallback_for_unavailable_reader_or_untrusted_window_arguments(self):
        from qa_ui_auto.browser_x11_client_geometry import read
        with patch('qa_ui_auto.browser_x11_client_geometry.subprocess.run', side_effect=FileNotFoundError) as run:
            with self.assertRaises(StepError):
                read('37')
            self.assertEqual(run.call_count, 1)
            for value in ('-root', '0', '0x100000000', 'A', '0x25 -root', '', '6068487210'):
                with self.assertRaises(StepError):
                    read(value)
            self.assertEqual(run.call_count, 1)

    def test_movement_before_delivery_fails_without_a_replacement_coordinate(self):
        from qa_ui_auto.browser_x11_client_geometry import require_same
        before={"x":314,"y":111,"width":1280,"height":800}
        require_same(before, dict(before))
        for field in before:
            with self.subTest(field=field), self.assertRaises(StepError):
                require_same(before, {**before,field:before[field]+1})
