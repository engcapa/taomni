"""Summaries of mismatches in synthetic Wayland QA buffers."""

import copy
import hashlib
import unittest

from test_weston import blank
from weston_evidence import check_observation
from weston_pixels import SIZE, differences


class Differences(unittest.TestCase):
    def test_all_bytes_and_borders_are_counted(self):
        data = bytearray(b"\xff" * SIZE)
        self.assertEqual(differences(data), {"changed": 0, "fourth": 0, "inner": 0, "bounds": None})
        data[3] = 0
        data[-2] = 0
        self.assertEqual(differences(data),
                         {"changed": 2, "fourth": 1, "inner": 0, "bounds": [0, 0, 800, 500]})
        data[(16 * 800 + 16) * 4] = 0
        data[(483 * 800 + 783) * 4 + 1] = 0
        self.assertEqual(differences(data)["inner"], 2)
        with self.assertRaises(ValueError):
            differences(data[:-1])

    def test_a_single_pixel_is_never_a_blank_surface(self):
        data = bytearray(b"\xff" * SIZE)
        offset = (800 * 250 + 400) * 4
        data[offset:offset+3] = b"\0" * 3
        expected = {"changed": 3, "fourth": 0, "inner": 3, "bounds": [400, 250, 401, 251]}
        self.assertEqual(differences(data), expected)
        report = blank()
        row = report["weston"]["frames"][0]
        row.update(sha256=hashlib.sha256(data).hexdigest(), difference=expected)
        with self.assertRaises(ValueError):
            check_observation(report)
        report["weston"]["consistentBlank"] = False
        check_observation(report)
        for patch in (
            {"inner": 4}, {"changed": 5}, {"changed": True}, {"fourth": 2},
            {"bounds": [400, 250, 400, 251]}, {"bounds": [0, 0, 1, 1]},
            {"bounds": [400, 250, 801, 251]}, {"bounds": [0, 0, 1, 501]},
            {"bounds": [1, False, 3, 4]}, {"bounds": None}, {"inner": 0},
            {"raw": "not allowed"},
        ):
            bad = copy.deepcopy(report)
            bad["weston"]["frames"][0]["difference"].update(patch)
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                check_observation(bad)

    def test_no_incompatible_or_incomplete_witness(self):
        for bad in (None, [], {"changed": 0}, {"changed": 1, "fourth": 1, "bounds": [0, 0, 1, 1], "inner": 0}):
            record = blank()
            record["weston"]["frames"][1]["difference"] = bad
            with self.assertRaises(ValueError):
                check_observation(record)
