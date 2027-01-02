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


class OriginLogTests(unittest.TestCase):
    def test_truncated_capture_keeps_only_scoped_categories_and_deletes_raw_log(self):
        import json
        import tempfile
        from qa_ui_auto.fixtures.browser_compat.chrome_preflight_log import classify

        host = "secret.bv3.example.org"
        codes = {"URL_REQUEST_START_JOB": 1, "TCP_CONNECT_ATTEMPT": 2,
                 "SSL_CONNECT": 3, "private-name": 4}
        events = [
            (1, 100, {"url": f"https://{host}:{origin.TLS}/sensitive"}),
            (2, 101, {"address": f"[{origin.V6}]:{origin.TLS}"}),
            (2, 101, {"net_error": -118}),
            (2, 102, {"address": f"{origin.IP}:{origin.TLS}"}),
            (4, 100, {"cookie": "secret", "source_dependency": {"id": 205}}),
            (3, 205, {"source_dependency": {"id": 206}}),
            (4, 206, {"net_error": -102}),
            (1, 103, {"url": f"https://{host}:{origin.TLS}.invalid/sensitive"}),
            (3, 103, {"net_error": -202}),
        ]
        data = json.dumps(dict(constants={"logEventTypes": codes}, events=[
            dict(type=kind, source=dict(id=source), params=params)
            for kind, source, params in events]))
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "private.json"
            for text in (data, data[:-2] + ',\n{"type":'):
                path.write_text(text, encoding="utf-8")
                self.assertEqual(classify(path, host), dict(stages=["attempt", "request", "tls"],
                                 failures=["connectTimeout", "refused"], attempts=["ipv4", "ipv6"]))
                self.assertFalse(path.exists())
            for broken in ("not a log", "{}", ""):
                path.write_text(broken, encoding="utf-8")
                self.assertEqual(classify(path, host), {"status": "unavailable"})
                self.assertFalse(path.exists())

    def test_literal_controls_cannot_satisfy_the_required_named_request(self):
        from qa_ui_auto.fixtures.browser_compat.chrome_preflight_log import CONTROL_NAMES, control_urls
        lab = sample()
        lab.bind = Mock(side_effect=lambda name, **_: name)
        self.assertEqual(control_urls(lab), list(CONTROL_NAMES))
        self.assertEqual({(call.kwargs["host"], call.kwargs["secure"])
                          for call in lab.bind.call_args_list},
                         {(ip, secure) for ip in (origin.IP, origin.V6) for secure in (True, False)})
        self.assertNotIn(origin.TASK, CONTROL_NAMES)
        lab.rows = [dict(lab.rows[0], task=key) for key in CONTROL_NAMES]
        with self.assertRaises(StepError):
            origin.verify_document(lab)
        case = SimpleNamespace(number=35, lab=lab)
        lab.count = Mock(return_value=1)
        result = {}
        with patch.object(origin.chrome_reference, "opened", side_effect=StepError("fixture-only")):
            origin.observe_literals(case, result)
        self.assertEqual(result, dict(literalPhase="incomplete",
                                     literalRequests=dict.fromkeys(CONTROL_NAMES, 1)))
