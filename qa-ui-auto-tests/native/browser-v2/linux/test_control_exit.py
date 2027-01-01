"""Keep exit evidence without reaping the exact child ahead of the shutdown guard."""
from __future__ import annotations

import os
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from control_clock import Clock
from control_history import History, termination
from sandbox_observer import identity


class ExitAttribution(unittest.TestCase):
    def test_real_private_child_is_still_waitable_by_the_original_collector(self):
        child = os.fork()
        if child == 0:
            os._exit(47)
        try:
            # Confirm the zombie is stable before observing it, without reaping it.
            os.waitid(os.P_PID, child, os.WEXITED | os.WNOWAIT)
            row = identity(Path("/proc") / str(child))
            self.assertEqual(row[1:], (os.getpid(), "Z"))
            observer = History(Clock({}))
            for _ in range(2):
                observer.sample({child: row})
            recorded = observer.receipt()["processes"][0]["exit"]
            self.assertEqual(recorded["phase"], "Z")
            self.assertEqual(recorded["parent"], os.getpid())
            self.assertEqual(recorded["result"], {"kind": "exit", "value": 47})
            self.assertEqual(observer.failures, {"exited-before-release"})
            self.assertIsNone(termination(child, (row[0] + 1, *row[1:])))
        finally:
            pid, status = os.waitpid(child, 0)
        self.assertEqual((pid, os.waitstatus_to_exitcode(status)), (child, 47))

    def test_no_wait_for_an_unrelated_or_non_zombie_process(self):
        with patch("os.pidfd_open") as opened:
            for row in ((1, os.getpid() + 1, "Z"), (1, os.getpid(), "S"), (1, os.getpid(), "X")):
                self.assertIsNone(termination(27, row))
            opened.assert_not_called()

    def test_never_transfer_a_signal_result_across_replacement_or_unknown_cause(self):
        row = (123, os.getpid(), "Z")
        for pid, code, last, result in [
            (51, os.CLD_KILLED, row, {"kind": "signal", "value": 9}),
            (51, os.CLD_DUMPED, row, {"kind": "core", "value": 9}),
            (52, os.CLD_KILLED, row, None),
            (51, os.CLD_STOPPED, row, None),
            (51, os.CLD_KILLED, (124, os.getpid(), "Z"), None),
        ]:
            status = SimpleNamespace(si_pid=pid, si_code=code, si_status=9)
            with patch("os.pidfd_open", return_value=4), patch("os.close") as close, \
                    patch("control_history.identity", side_effect=(row, last)), \
                    patch("os.waitid", return_value=status) as wait:
                self.assertEqual(termination(51, row), result)
                wait.assert_called_once_with(os.P_PIDFD, 4, os.WEXITED | os.WNOHANG | os.WNOWAIT)
                close.assert_called_once_with(4)
