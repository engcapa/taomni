"""Read-only replay of diagnostics must be disjoint from the launch gate."""
from __future__ import annotations

import copy
import unittest

from gpu_order_receipt import DISPLAY, EVENTS, SCHEMA, check_blank, check_selection
from receipt_replay import installation, MODES


def diagnostic():
    return {"requested": dict.fromkeys(("matrix", "loss", "x11", "nested"), False),
            "schema": SCHEMA, "gpuOrderControl": True, "sandboxGatePassed": False,
            "blankOnly": [{"topology": "direct", "backend": mode} for mode in MODES]}


def refused():
    return {"events": list(EVENTS), "topology": "direct", "gpuOrderControl": True,
            "fixtureReleased": False, "frames": {"blank": {"observed": True, "marker": False}}}


class GpuOrderEvidence(unittest.TestCase):
    def test_disjoint_envelopes(self):
        report = diagnostic()
        self.assertIsNone(check_selection(report))
        with self.assertRaisesRegex(ValueError, "incomplete Linux run"):
            installation(None, report)
        for extras in ({"gpuOrderControl": False}, {"blankOnly": []}):
            with self.subTest(extras=extras), self.assertRaisesRegex(ValueError, "incomplete Linux run"):
                installation(None, {"schema": "linux-cef-qa-v2", **extras})
        for field, value in (("gpuOrderControl", 1), ("sandboxGatePassed", True),
                             ("schema", "linux-cef-qa-v2"), ("lossPassed", False),
                             ("controls", []), ("compositors", []), ("materialization", {})):
            with self.subTest(field=field), self.assertRaises(ValueError):
                check_selection({**report, field: value})
        for flag in report["requested"]:
            for value in (0, True):
                other = copy.deepcopy(report)
                other["requested"][flag] = value
                with self.assertRaises(ValueError):
                    check_selection(other)

    def test_display_only_receipts_and_switches_cannot_cross_scopes(self):
        report = diagnostic()
        del report["gpuOrderControl"]
        report.update(schema=DISPLAY, displayBlankControl=True)
        self.assertIsNone(check_selection(report, display=True))
        with self.assertRaises(ValueError):
            check_selection(report)
        with self.assertRaises(ValueError):
            check_selection(diagnostic(), display=True)
        with self.assertRaises(ValueError):
            check_selection({**report, "gpuOrderControl": False}, display=True)
        row = refused()
        del row["gpuOrderControl"]
        row["displayBlankControl"] = True
        reasons = ["blank-only-display"]
        with self.assertRaises(ValueError):
            check_blank(row, reasons, display=True)
        row["events"][0] = "display-blank"
        self.assertIsNone(check_blank(row, reasons, display=True))
        with self.assertRaises(ValueError):
            check_blank(row, reasons)
        with self.assertRaises(ValueError):
            check_blank({**row, "gpuOrderControl": True}, reasons, display=True)

    def test_each_display_once_and_direct_only(self):
        for index in range(len(MODES)):
            for bad in ("host", "partial", "duplicate"):
                other = diagnostic()
                rows = other["blankOnly"]
                if bad == "host":
                    rows[index]["topology"] = "host"
                elif bad == "partial":
                    del rows[index]
                else:
                    rows[index] = rows[index - 1]
                with self.subTest(index=index, bad=bad), self.assertRaises(ValueError):
                    check_selection(other)

    def test_an_incomplete_study_must_include_its_failure(self):
        reasons = ["blank-only-gpu-order"]
        self.assertIsNone(check_blank(refused(), reasons))
        row = refused()
        row["events"].pop()
        with self.assertRaises(ValueError):
            check_blank(row, reasons)
        row["failure"] = "channel-closed"
        self.assertIsNone(check_blank(row, reasons))

    def test_an_unobservable_blank_is_a_negative_result_without_pixels(self):
        evidence = refused()
        frame = {"observed": False, "owner": 7, "reason": "unverified-x11-surface"}
        evidence["frames"] = {"blank": frame}
        reasons = ["blank-only-gpu-order", "unknown-blank"]
        self.assertIsNone(check_blank(evidence, reasons))
        for change in ({"marker": False}, {"owner": True}, {"reason": "other"}, {"observed": 0}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_blank({**evidence, "frames": {"blank": {**frame, **change}}}, reasons)

    def test_ordinary_acknowledgement_and_every_marker_are_rejected(self):
        with self.assertRaises(ValueError):
            check_blank(refused(), [])
        for changes in ({"events": ["accepted"], "failure": "unexpected-startup-event"},
                        {"fixtureReleased": 0}, {"fixtureReleased": True}, {"topology": "host"},
                        {"gpuOrderControl": False}, {"frames": {"fixture": {"marker": False}}},
                        {"frames": {"blank": {"marker": True}}}, {"lateCommand": {"event": "fixture"}},
                        *({"events": EVENTS[:3] + [event] + EVENTS[3:]}
                          for event in ("script", "fixture-sent", "pixels", "accepted"))):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                check_blank({**refused(), **changes}, ["blank-only-gpu-order"])
