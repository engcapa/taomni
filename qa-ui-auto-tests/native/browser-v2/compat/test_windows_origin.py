"""No Chrome launch or network access in these contract tests."""
from contextlib import contextmanager
import os
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import windows_origin as origin
from qa_ui_auto.steps import StepError


def sample(**changes):
    row = dict(task=origin.TASK, route="direct", tls=True, method="GET", milestone=158, v6=True)
    row.update(changes)
    return SimpleNamespace(rows=[row], access=SimpleNamespace(reference_hello=1), seen=Mock(return_value=1))


class ReferenceOriginTests(unittest.TestCase):
    def test_both_addresses_and_fresh_browser_are_required(self):
        self.assertEqual(origin.verify_document(sample()), "IPv6")
        self.assertEqual(origin.verify_document(sample(v6=False)), "IPv4")
        for key, value in (("tls", False), ("task", "other"), ("method", "POST"),
                           ("route", "system"), ("milestone", 157)):
            with self.subTest(key=key), self.assertRaises(StepError):
                origin.verify_document(sample(**{key: value}))
        for invalid in ("duplicate", "readiness", "hello"):
            lab = sample()
            if invalid == "duplicate":
                lab.rows *= 2
            elif invalid == "readiness":
                lab.seen.return_value = 0
            else:
                lab.access.reference_hello = 0
            with self.subTest(invalid=invalid), self.assertRaises(StepError):
                origin.verify_document(lab)

    def test_probe_cleanup_and_aggregate_classification(self):
        events = []

        def lab(case):
            case.stack.callback(events.append, "closed")
            return sample()

        @contextmanager
        def failed(case, task, route):
            events.append(route)
            case.record(task + "-input", {"path": "not for reporting"})
            case.record(task + "-startup", {"categories": ["dns"]})
            raise StepError("not for reporting")
            yield

        result = {}
        with (patch.object(origin, "Lab", side_effect=lab),
              patch.object(origin, "tls_alias", side_effect=lambda _, address: events.append(address)),
              patch.object(origin.chrome_reference, "opened", failed),
              self.assertRaises(StepError)):
            origin.exercise(result)
        self.assertEqual(events, [origin.IP, origin.V6, "direct", "closed"])
        self.assertEqual(result, dict(phase="chrome", IPv4=True, IPv6=True, startup={"categories": ["dns"]}))

    def test_no_local_or_mixed_authorization(self):
        with patch.dict(os.environ, {}, clear=True), self.assertRaises(StepError):
            origin.main()
