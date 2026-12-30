"""CEF launch requests survive short-lived processes but cannot replace a role observation."""
import unittest
from unittest.mock import Mock

from control import admit
from control_clock import Clock
from control_review import review
from launch_evidence import parse
from test_control_admission import pending
from test_control_review import complete


class CountedHeartbeats(unittest.TestCase):
    def test_exact_wire_format_and_saturation(self):
        values = parse("pong/0102030405060708ff")
        self.assertEqual(values, {
            "renderer": 1, "gpu-process": 2, "network": 3, "storage": 4,
            "audio": 5, "decoder": 6, "zygote": 7, "other": 8, "unsafe": 255,
        })
        for bad in ("pong", "pong/", "pong/00000000000000001", "pong/0102030405060708123",
                    "pong/01020304050607080F", "pong/010203040506070809\n"):
            with self.subTest(message=bad), self.assertRaises(ValueError):
                parse(bad)

    def test_regression_stops_the_session_before_heartbeat_credit(self):
        report = {}
        clock = Clock(report)
        channel = Mock()
        channel.receive.side_effect = ["pong/010200000000000000", "pong/010100000000000000"]
        clock.heartbeat(channel)
        with self.assertRaisesRegex(ValueError, "decreasing-launch-count"):
            clock.heartbeat(channel)
        self.assertEqual(report["pongs"], 1)
        self.assertEqual(len(report["launchCounts"]), 1)
        self.assertFalse(report["fixtureReleased"])

    def test_clean_process_rows_cannot_supersede_an_earlier_intent(self):
        for name, n, expected in (
            ("other", 1, "unknown-launch"),
            ("unsafe", 1, "unsafe-launch"),
            ("gpu-process", 2, "gpu-process:unmatched-launch"),
            ("network", 2, "network:unmatched-launch"),
            ("renderer", 0, "renderer:launch-coverage"),
            ("renderer", 255, "launch-count-overflow"),
        ):
            for host in (False, True):
                with self.subTest(name=name, n=n, host=host):
                    candidate = pending(host)
                    candidate["launchCounts"][0][name] = n
                    self.assertFalse(admit(candidate))
                    result = complete(host)
                    result["launchCounts"][0][name] = n
                    reasons = review(result)
                    self.assertIn(expected, reasons)
                    self.assertIn("unauthorized-fixture", reasons)
                    if n > 1:
                        self.assertIn("decreasing-launch-count", reasons)

    def test_only_the_pre_navigation_counts_can_inform_the_send_decision(self):
        result = complete()
        result["launchCounts"][3]["unsafe"] = 1
        self.assertIn("unsafe-launch", review(result))
        self.assertNotIn("unauthorized-fixture", review(result))
        result["launchCounts"].pop()
        self.assertIn("launch-counts-missing", review(result))
        self.assertNotIn("unauthorized-fixture", review(result))

    def test_missing_counts_types_and_duplicate_reports(self):
        for replacement in (None, [], {}, 0, "metadata"):
            self.assertFalse(admit({**pending(True), "launchCounts": replacement}))
        data = pending(False)
        data["launchCounts"].append(data["launchCounts"][-1])
        self.assertFalse(admit(data))
        for invalid in (True, -1, 256, 1.0, None):
            data = pending(True)
            data["launchCounts"][2]["gpu-process"] = invalid
            self.assertFalse(admit(data))
