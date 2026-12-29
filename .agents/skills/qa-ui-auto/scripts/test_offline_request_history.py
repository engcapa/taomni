import json
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Lock
from types import SimpleNamespace
import unittest
from unittest.mock import Mock
from urllib.parse import urlsplit

from qa_ui_auto.browser_probes import assert_browser_requests_browser
from qa_ui_auto.offline_request_history import CASE, PolicyTraffic, setup
from qa_ui_auto.steps import StepError


class OfflineRequestHistoryTests(unittest.TestCase):
    def setUp(self):
        d = TemporaryDirectory()
        self.addCleanup(d.cleanup)
        root = Path(d.name).resolve()
        self.log = root / "browser-site.jsonl"
        self.log.touch()
        self.ctx = SimpleNamespace(
            case_id=CASE, case_dir=root, cfg={"app": {"mode": "browser"}},
            browser_site_servers=SimpleNamespace(origin="http://127.0.0.1:42831",
                                                nonce="a" * 32, lock=Lock(), log=self.log),
            page=Mock(), dry_run=False,
        )
        self.seq = 0
        self.ctx.page.evaluate.side_effect = self.control
        self.args = {"count": 0, "path": "/bv2-policy-image", "timeout_sec": .01}

    def control(self, script, url):
        self.assertIn('method: "HEAD"', script)
        self.assertIn('credentials: "omit"', script)
        self.ctx.offline_policy_traffic.capture(SimpleNamespace(url=url, method="HEAD"))
        self.seq += 1
        sample = dict(path=urlsplit(url).path, method="HEAD", server="origin", via="direct", status=200)
        self.add({**sample, "event": "request", "seq": self.seq, "query": ""})
        self.add({**sample, "event": "response", "cancelled": False})
        return True

    def add(self, event):
        with self.log.open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(event) + "\n")

    def test_requires_listener_and_context_even_after_a_reload(self):
        setup(self.ctx)
        traffic = self.ctx.offline_policy_traffic
        self.ctx.page.context.on.assert_called_once_with("request", traffic.listener)
        for i, args in enumerate((self.args, {"count": 0, "url_contains": "/bv2-policy-", "timeout_sec": .01}), 2):
            self.assertIn(f"{i} controls", assert_browser_requests_browser(self.ctx, args))
        receipts = self.ctx.case_dir / "browser-site-observations.jsonl"
        rows = [json.loads(line) for line in receipts.read_text("utf8").splitlines()]
        self.assertEqual([row["controls"] for row in rows], [2, 3])
        self.assertTrue(all(row["mode"] == "browser-context-and-loopback" and row["observed"] == 0
                            for row in rows))
        traffic.close()
        traffic.close()
        self.ctx.page.context.remove_listener.assert_called_once_with("request", traffic.listener)
        with self.assertRaises(StepError):
            traffic.check(self.ctx)

    def test_a_missing_or_replaced_observer_does_not_prove_zero(self):
        with self.assertRaises(StepError):
            assert_browser_requests_browser(self.ctx, self.args)
        setup(self.ctx)
        self.ctx.page = Mock()
        with self.assertRaises(StepError):
            assert_browser_requests_browser(self.ctx, self.args)

    def test_unobserved_positive_control_fails(self):
        self.ctx.page.evaluate.side_effect = None
        self.ctx.page.evaluate.return_value = True
        with self.assertRaises(StepError):
            setup(self.ctx)

    def test_attempt_without_server_receipt_is_a_failure_and_redacted(self):
        setup(self.ctx)
        self.ctx.offline_policy_traffic.capture(SimpleNamespace(
            url="http://127.0.0.1:42831/bv2-policy-script?private=hidden", method="GET"))
        with self.assertRaises(StepError) as raised:
            assert_browser_requests_browser(self.ctx, self.args)
        self.assertNotIn("hidden", str(raised.exception))

    def test_listener_activity_without_context_event_fails(self):
        setup(self.ctx)
        self.add({"event": "request", "method": "GET", "path": "/bv2-policy-image"})
        with self.assertRaises(StepError):
            assert_browser_requests_browser(self.ctx, self.args)

    def test_replaced_evidence_cannot_certify_a_quiet_period(self):
        setup(self.ctx)
        saved = self.log.read_text("utf8")
        for content in ("", saved.replace("HEAD", "GET"), saved.replace("direct", "custom"),
                        saved.replace("observer", "unrelated"), saved.replace("false", "true")):
            self.log.write_text(content, "utf8")
            with self.subTest(content=content), self.assertRaises(StepError):
                self.ctx.offline_policy_traffic.check(self.ctx)

    def test_scope_cannot_be_redirected_to_another_address_or_unrelated_case(self):
        self.ctx.browser_site_servers.origin = "https://outside.invalid"
        with self.assertRaises(StepError):
            PolicyTraffic(self.ctx)
        self.ctx.page.evaluate.assert_not_called()
        self.ctx.browser_site_servers.origin = "http://127.0.0.1:42831"
        self.ctx.case_id = "TC-OTHER"
        with self.assertRaises(StepError):
            PolicyTraffic(self.ctx)
        self.ctx.page.evaluate.assert_not_called()
