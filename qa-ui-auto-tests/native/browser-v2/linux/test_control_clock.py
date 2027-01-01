"""The Linux control must fail closed across late, missing and stale observations."""
from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from control import admit, startup, stop
from control_clock import Clock, CONTROL_MS, HEARTBEAT_MS
from control_history import History
from test_control_review import complete, model_zygote
from mapped_system import Inventory
from sandbox_observer import CLIENT, RUNTIME, describe_arguments, mapped_images
from x11_surface import FRAME, GREEN, WIDTH, WHITE, marker, png


@model_zygote
class Deadlines(unittest.TestCase):
    def setUp(self):
        self.ns = 0
        now = patch("control_clock.time.monotonic_ns", side_effect=lambda: self.ns)
        now.start()
        self.addCleanup(now.stop)
        self.report = {"topology": "host", "events": []}
        self.clock = Clock(self.report)
        self.link = Mock()
        self.link.receive.return_value = "pong/010101000000000000g"

    def advance(self, ms):
        self.ns += ms * 1_000_000

    def test_repeated_heartbeat_has_only_one_outstanding_request(self):
        self.link.receive.side_effect = lambda timeout: self.advance(125) or "pong/010101000000000000g"
        self.clock.heartbeat(self.link)
        self.clock.heartbeat(self.link)
        self.assertEqual(self.report["heartbeatMs"], [125, 125])
        self.assertEqual(self.link.receive.call_args.args, (3.0,))
        self.clock.send(self.link, "ping")
        for item in ("close", "fixture", "ping"):
            with self.assertRaisesRegex(ValueError, "outstanding-heartbeat"):
                self.clock.send(self.link, item)
        self.assertFalse(self.report["fixtureReleased"])

    def test_a_pong_read_at_the_deadline_never_counts(self):
        self.link.receive.side_effect = lambda timeout: self.advance(HEARTBEAT_MS) or "pong/010101000000000000g"
        with self.assertRaisesRegex(ValueError, "heartbeat-deadline"):
            self.clock.heartbeat(self.link)
        self.assertEqual(self.report["pongs"], 0)
        self.assertFalse(self.report["heartbeatMs"])

    def test_slow_write_cannot_rearm_a_heartbeat_or_hide_a_release(self):
        for command, timeout in (("fixture", CONTROL_MS), ("ping", HEARTBEAT_MS)):
            record = {}
            clock = Clock(record)
            self.link.send.side_effect = lambda _: self.advance(timeout)
            with self.assertRaisesRegex(ValueError, "deadline"):
                clock.send(self.link, command)
            self.assertEqual(record["lateCommand"], {"event": command, "ms": timeout})
            self.assertEqual(record["fixtureReleased"], command == "fixture")

    def test_no_commands_after_stall_and_bounded_close_wait(self):
        self.advance(CONTROL_MS)
        with self.assertRaisesRegex(ValueError, "control-deadline"):
            self.clock.send(self.link, "fixture")
        self.link.send.assert_not_called()
        self.link.receive.return_value = "stopped"
        self.clock = Clock(self.report)
        process = Mock()
        process.wait.side_effect = lambda timeout: self.advance(CONTROL_MS) or 0
        with self.assertRaisesRegex(ValueError, "control-deadline"):
            stop(self.link, process, self.clock)
        self.assertEqual(self.report["events"], ["close-sent", "stopped"])

    def test_handshake_startup_order_and_unrequested_pongs(self):
        history = Mock()
        self.link.receive.side_effect = [TimeoutError, "engine", "initialized", "blank"]
        startup(self.report, self.link, history, self.clock, 25)
        history.bind_control.assert_called_once_with("host", 25)
        self.assertEqual(self.report["events"], ["accepted", "engine", "initialized", "blank"])
        for unexpected in ("initialized", "pong", "stopped", "script", "blank"):
            self.link.receive.side_effect = [unexpected]
            with self.assertRaisesRegex(ValueError, "unexpected-startup"):
                startup(self.report, self.link, history, self.clock, 25)

    def test_fixture_requires_three_clean_samples_and_a_verified_blank(self):
        base = complete()
        base.update(phase="deciding", fixtureReleased=False, pongs=3,
                    events=base["events"][:4], timeline=base["timeline"][:4],
                    heartbeatMs=base["heartbeatMs"][:3], launchCounts=base["launchCounts"][:3],
                    requestGuards=base["requestGuards"][:3])
        del base["frames"]["fixture"]
        self.assertTrue(admit(base))
        for change in [dict(frames={"blank": {"marker": True}}), dict(blankWindow=False),
                       dict(samples=base["samples"][:-1]), dict(pongs=2),
                       dict(lateCommand={"event": "fixture"})]:
            self.assertFalse(admit({**base, **change}))
        for row in base["samples"]:
            row["blockers"].append("network:unsafe")
            self.assertFalse(admit(base))
            row["blockers"].clear()


class TransientEvidence(unittest.TestCase):
    def test_earlier_unsafe_role_remains_a_blocker_after_a_clean_replacement(self):
        row = (501, 5, "S")
        history = History(Clock({}))
        args = (CLIENT + "\0--type=utility\0--utility-sub-type=network.mojom.NetworkService"
                "\0--service-sandbox-type=none\0--no-sandbox").encode()
        with patch("control_history.child_usage", return_value={
                "minorFaults": 0, "majorFaults": 0, "userTicks": 0, "systemTicks": 0}), \
             patch("control_history.read_arguments", return_value=describe_arguments(args)):
            history.sample({51: row})
        later = [{"role": "network", "pid": 51, "start": 502, "parent": 5}]
        self.assertEqual(set(history.check_final(later)),
                         {"unsafe-option", "unsafe-service", "absent-startup-identity", "missing-final-identity"})
        self.assertIn("role-churn", history.check_final([]))
        self.assertFalse(history.receipt()["continuousObservation"])

    def test_missing_initial_census_and_reparenting(self):
        history = History(Clock({}))
        with patch("control_history.read_arguments", side_effect=PermissionError):
            history.sample({51: (501, 5, "S")})
            history.sample({51: (501, 3, "Z")})
        self.assertEqual(history.failures, {"startup-gap", "reparented", "exited-before-release"})
        with patch("control_history.processes", return_value={}):
            history.bind_control("host", 51)
        self.assertIn("second-channel-owner", history.failures)

    def test_executable_maps_require_the_signed_inode_and_not_just_its_name(self):
        with tempfile.TemporaryDirectory() as directory:
            original = Path(directory).stat()
            dev = f"{os.major(original.st_dev):02x}:{os.minor(original.st_dev):02x}"
            prefix = f"0-1 r-xp 0 {dev} {original.st_ino} "
            rows = [prefix + path for path in (CLIENT, RUNTIME + "/libcef.so")]
            with patch.object(Path, "lstat", return_value=original):
                self.assertTrue(mapped_images(rows, CLIENT, "browser", Inventory())["mappedExpectedCef"])
                self.assertFalse(mapped_images(rows[:1], CLIENT, "browser", Inventory())["mappedExpectedCef"])
                for bad, reason in [(prefix + "/tmp/libcef.so", "unexpected-library"),
                                    (prefix + RUNTIME + "/extra.so", "extra-image"),
                                    (f"0-1 r-xp 0 {dev} 0 " + CLIENT, "stale-mapped-image")]:
                    with self.assertRaisesRegex(ValueError, reason):
                        mapped_images(rows + [bad], CLIENT, "browser", Inventory())

    def test_frame_needs_both_background_and_visible_text(self):
        raw = GREEN * (FRAME // 3)
        self.assertFalse(marker(raw))
        self.assertFalse(marker(WHITE * (FRAME // 3)))
        self.assertTrue(marker(WHITE * WIDTH + raw[WIDTH*3:]))
        self.assertFalse(marker(WHITE * WIDTH + raw[WIDTH*3:-3] + WHITE))
        self.assertTrue(png(raw).startswith(b"\x89PNG\r\n\x1a\n"))
        for invalid in (raw[:-1], raw + b"\0", b""):
            for method in (marker, png):
                with self.assertRaisesRegex(ValueError, "frame-size"):
                    method(invalid)


if __name__ == "__main__":
    unittest.main()
