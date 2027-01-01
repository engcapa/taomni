"""Test startup census reconciliation, including a child already waited for."""
from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from control_clock import Clock
from control_history import CHILD_USAGE, History, child_usage, no_child_usage
from sandbox_observer import CLIENT, describe_arguments, identity
from test_control_admission import pending
from test_control_review import complete
from control_review import permit_fixture, review


class WaitedForChildren(unittest.TestCase):
    def test_distinguish_own_work_and_cumulative_waited_child_fields(self):
        with tempfile.TemporaryDirectory() as root:
            entry = Path(root) / "34"
            entry.mkdir()
            stat = entry / "stat"
            stat.write_bytes(b"34 (odd )\n) name) S 12 0 0 0 0 0 10 11 12 13 14 15 16 17 0 0 0 0 22\n")
            usage = child_usage(entry, 22, 12)
            self.assertEqual(usage, {"minorFaults": 11, "majorFaults": 13, "userTicks": 16, "systemTicks": 17})
            for start, parent in ((21, 12), (22, 11)):
                with self.assertRaises(ValueError):
                    child_usage(entry, start, parent)
            raw = stat.read_bytes()
            for invalid in (raw.replace(b"34 (", b"45 ("), raw.replace(b" S ", b" Z "),
                            raw.replace(b" 13 ", b" -1 "), raw[:15]):
                stat.write_bytes(invalid)
                with self.assertRaises((ValueError, IndexError)):
                    child_usage(entry, 22, 12)

    def test_private_parent_waits_for_its_child_before_the_first_sample(self):
        # Isolate the parent's accounting from other tests and their children.
        parent = os.fork()
        if not parent:
            try:
                pid = os.getpid()
                entry = Path("/proc") / str(pid)
                row = identity(entry)
                if not no_child_usage(child_usage(entry, *row[:2])):
                    os._exit(10)
                child = os.fork()
                if not child:
                    data = bytearray(1024 * 1024)
                    data[::4096] = b"x" * 256
                    os._exit(0)
                if os.waitpid(child, 0) != (child, 0):
                    os._exit(11)
                observer = History(Clock({}))
                with patch("control_history.read_arguments", return_value=describe_arguments(CLIENT.encode())):
                    observer.sample({pid: row})
                item = observer.receipt()["processes"][0]
                if "reaped-before-release" not in observer.failures or item["childUsage"]["minorFaults"] <= 0:
                    os._exit(12)
                os._exit(0)
            finally:
                os._exit(13)
        self.assertEqual(os.waitpid(parent, 0), (parent, 0))

    def test_a_later_zero_or_disappearance_cannot_clear_a_refusal(self):
        usage = dict.fromkeys(CHILD_USAGE, 0)
        observer = History(Clock({}))
        with patch("control_history.read_arguments", return_value=describe_arguments(CLIENT.encode())), \
                patch("control_history.child_usage", side_effect=[dict(usage, userTicks=4), usage]):
            for _ in range(2):
                observer.sample({11: (95, 3, "S")})
        observer.sample({})
        reasons = observer.check_final([{"pid": 11, "start": 95, "parent": 3, "role": "browser"}])
        for reason in ("reaped-before-release", "child-accounting-regressed", "missing-final-identity"):
            self.assertIn(reason, reasons)

    def test_live_and_offline_review_recompute_coverage_without_blocker_labels(self):
        usage = dict.fromkeys(CHILD_USAGE, 0)
        changes = [{"childUsage": value} for value in [
            None, {}, {**usage, "pid": 0}, {**usage, "userTicks": False}, {**usage, "minorFaults": 0.0},
            *({**usage, field: 1} for field in CHILD_USAGE),
        ]]
        changes.extend([{"lastSample": 13}, {"lastSample": 14.0}])
        for host in (True, False):
            for change in changes:
                with self.subTest(host=host, change=change):
                    live = pending(host)
                    archived = complete(host)
                    for report in (live, archived):
                        report["history"]["processes"][0].update(change)
                    self.assertFalse(permit_fixture(live))
                    self.assertIn("history-mismatch", review(archived))
