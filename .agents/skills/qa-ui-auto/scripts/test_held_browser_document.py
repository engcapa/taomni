"""A real run-owned server is still holding the original response when Stop is observed."""
from concurrent.futures import ThreadPoolExecutor
import http.client
from pathlib import Path
import tempfile
import unittest
import json
from types import SimpleNamespace as NS
from qa_ui_auto.slow_navigation_observation import check
from qa_ui_auto.steps import StepError
from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.fixtures.browser_slow_document import HeldDocument

class HeldPage(unittest.TestCase):
    def test_no_successful_response_before_stop_no_second_request_and_no_server_replay(self):
        with tempfile.TemporaryDirectory() as name:
            server=BrowserServers(Path(name), "ordinary-stop-contract", hold_slow=True)
            def get():
                conn=http.client.HTTPConnection(server.origin_host,server.origin_port, timeout=5)
                try:
                    conn.request("GET","/slow")
                    with self.assertRaises(http.client.RemoteDisconnected): conn.getresponse()
                finally: conn.close()
            try:
                with ThreadPoolExecutor(max_workers=1) as pool:
                    pending=pool.submit(get)
                    self.assertTrue(server.slow_document.observe_pending(2));self.assertFalse(pending.done())
                    self.assertTrue(server.slow_document.finish_at_stop());pending.result(timeout=3)
                records=[json.loads(s)for s in server.log.read_text().splitlines()]
                self.assertEqual(sum(r['event']=='request' and r.get('path')=='/slow' for r in records),1)
                self.assertFalse(any(r.get('event')=='response' and r.get('status')==200 for r in records))
            finally:server.close()

    def test_missing_duplicate_timeout_and_teardown_do_not_attest_a_user_stop(self):
        held=HeldDocument();self.assertFalse(held.observe_pending(0));self.assertFalse(held.finish_at_stop())
        held.arrive("GET");held.arrive("GET");self.assertFalse(held.observe_pending(0));self.assertFalse(held.finish_at_stop());held.close()
        wrong=HeldDocument();wrong.arrive("HEAD");self.assertFalse(wrong.observe_pending(0));self.assertFalse(wrong.finish_at_stop())
        expired=HeldDocument();expired.arrive("GET");self.assertTrue(expired.observe_pending(0));expired.wait(0)
        self.assertFalse(expired.finish_at_stop())
        ended=HeldDocument();ended.arrive("GET");self.assertTrue(ended.observe_pending(0));ended.close();self.assertFalse(ended.finish_at_stop())

    def test_another_origin_case_keeps_the_normal_slow_page_contract(self):
        with tempfile.TemporaryDirectory() as name:
            server=BrowserServers(Path(name),"unrelated")
            try:self.assertIsNone(server.slow_document)
            finally:server.close()


class PhaseReceipts(unittest.TestCase):
    def test_native_receipt_requires_the_registered_case_and_original_hold(self):
        with tempfile.TemporaryDirectory() as tmp:
            h=HeldDocument();fc=NS(case_id="TC-BROWSER-002",browser_site_servers=NS(slow_document=h))
            c=NS(fixture_context=fc,case_dir=Path(tmp))
            h.arrive("GET");check(c,"pending",mode="native");check(c,"stopped",mode="native")
            with self.assertRaises(StepError):check(c,"stopped",mode="native")
            r=[json.loads(l)for l in (Path(tmp)/"browser-held-navigation.jsonl").read_text().splitlines()]
            self.assertEqual([v["passed"]for v in r],[True,True,False]);self.assertEqual(r[0]["source"],"original-held-http-response")
            fc.case_id="TC-BROWSER-001"
            with self.assertRaises(StepError):check(c,"pending",mode="native")

    def test_exact_case_retains_the_original_user_actions_and_ties_proof_to_their_results(self):
        import yaml
        f=next((Path(__file__).resolve().parents[4]/"qa-ui-auto-tests/cases").glob("TC-BROWSER-002-*.yaml"))
        case = yaml.safe_load(f.read_text())
        steps = case["steps"]
        held = next(r for r in case["verification"]["requirements"] if r["id"] == "R-STOP-HELD")
        first = steps.index({"assert_held_navigation": "pending"})
        self.assertEqual(steps[first - 1:first + 5], [
            {"wait_for": '[data-testid="browser-stop"]'},
            {"assert_held_navigation": "pending"},
            {"click": '[data-testid="browser-stop"]'},
            {"wait_for": '[data-testid="browser-reload"]'},
            {"assert_held_navigation": "stopped"},
            {"assert_count": {"selector": '[data-testid="browser-stop"]', "equal": 0}},
        ])
        self.assertTrue({first + 1, first + 4, first + 5} <= set(held["results"]))
        self.assertIn(first + 2, held["actions"])
