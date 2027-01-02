"""The handoff calibration is separate from, and cannot replace, the original controls."""
from __future__ import annotations

from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_compat import windows_trace as trace
import windows_trace as observer


class BrokerCalibration(unittest.TestCase):
    def test_exactly_one_local_exchange_and_no_ambiguity(self):
        self.assertEqual(observer.BROKER_STAGES, trace.BROKER_STAGES)
        expected = {key: 1 for key in observer.BROKER_STAGES}
        expected.update(kernelPaths=2, duplicates=0, stale=0, overflow=0, postUnsupported=0, postV0=0, postV1=0,
                        noConnectionId=0, outOfOrder=0, postAfterSend=0, lateSend=0)
        for version in (None, "postV0", "postV1", "postV2", "postUnsupported"):
            counts = dict(expected, postV2=0)
            if version:
                counts[version] = 1
            line = b"broker-stages " + b" ".join(str(n).encode() for n in counts.values()) + b"\r\n"
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, line)):
                result = observer.broker_control(Path("probe.exe"), Path("."))
                self.assertEqual(result["calibrated"], version in ("postV0", "postV1", "postV2"))
        for field in (None, *expected):
            counts = expected.copy()
            if field:
                counts[field] += 1
            line = b"broker-stages " + b" ".join(str(n).encode() for n in counts.values()) + b"\r\n"
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, line)) as run:
                result = observer.broker_control(Path("probe.exe"), Path("."))
                self.assertEqual(result["calibrated"], field is None, field)
                self.assertEqual(result["stages"], counts)
                run.assert_called_once_with([Path("probe.exe"), "--broker-control"], timeout=20,
                                            cwd=Path("."), capture_output=True)
            if not field:
                valid = line
        for code, output in ((5, valid), (0, valid + valid), (0, b""), (0, b"broker-stages private")):
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], code, output)):
                result = observer.broker_control(Path("probe.exe"), Path("."))
                self.assertFalse(result["calibrated"])
                self.assertNotIn("private", repr(result))

    def test_no_retry_or_elevation_after_timeout(self):
        with patch.object(subprocess, "run", side_effect=subprocess.TimeoutExpired("probe", 20)) as run:
            result = observer.broker_control(Path("probe.exe"), Path("."))
            run.assert_called_once()
            self.assertEqual(result, {"calibrated": False, "gap": "TimeoutExpired"})
