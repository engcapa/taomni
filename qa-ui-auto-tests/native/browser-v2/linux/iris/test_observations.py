"""The observer channel has no authority over the supervisor or display."""
import json
import sys
import tempfile
import unittest

import matrix


class ObserverChannel(unittest.TestCase):
    def test_child_cannot_override_the_wait_status_or_outer_facts(self):
        inside = dict(samples=[], events=[], handshake=False)
        for key in ("exit", "source", "nativeFrame", "seat", "windowClosed", "frameWithheld",
                    "releaseEligible", "documentReleased", "diagnosticPassed", "unknown"):
            payload = json.dumps(inside | {key: 0})
            cmd = [sys.executable, "-I", "-c", f"print({payload!r});raise SystemExit(9)"]
            report = dict(source="original", releaseEligible=False, documentReleased=False)
            original = report.copy()
            with self.subTest(key=key), tempfile.TemporaryFile() as log, self.assertRaises(ValueError):
                matrix.receive(cmd, None, log, report)
            self.assertEqual(report, original | {"exit": 9})

    def test_zero_exit_without_display_acknowledgement_is_rejected(self):
        data = dict.fromkeys(matrix.OBSERVATIONS) | dict(handshake=True, events=[], samples=[])
        cmd = [sys.executable, "-I", "-c", f"print({json.dumps(data)!r})"]
        report = {}
        with tempfile.TemporaryFile() as log, self.assertRaisesRegex(ValueError, "no native display"):
            matrix.receive(cmd, None, log, report)
        self.assertEqual(report, {"exit": 0})

    def test_no_duplicate_or_nonfinite_fields_even_in_nested_data(self):
        for raw in ('{"x":1,"x":2}', '{"x":[{"y":true,"y":false}]}',
                    '{"x":NaN}', '{"x":-Infinity}', '{"x":Infinity}', '{"x":1e999}'):
            with self.assertRaises(ValueError):
                matrix.decode(raw)

    def test_failed_child_may_report_partial_evidence_but_never_succeed_with_it(self):
        failure = dict(events=[], samples=[], handshake=False, rejectedAt="startup")
        self.assertEqual(matrix.observations(json.dumps(failure), {"exit": 1}), failure)
        full = dict.fromkeys(matrix.OBSERVATIONS) | dict(handshake=True, events=[], samples=[])
        self.assertEqual(matrix.observations(json.dumps(full), {"exit": 0}), full)
        for bad in (failure, full | dict(observerError="ValueError"), full | dict(handshake=False),
                    dict(handshake=True, samples=[], events=[])):
            with self.assertRaises(ValueError):
                matrix.observations(json.dumps(bad), {"exit": 0})
