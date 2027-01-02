"""An isolated HTTP/3 GET cannot be satisfied by TCP, CONNECT or an unsigned body."""
import http.client
import json
import unittest
from urllib.parse import urlsplit

import yaml

from native_build import ROOT
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.fixtures import browser_public_h3 as trial
from qa_ui_auto.fixtures.browser_compat import trusted_get as get
from qa_ui_auto.steps import StepError


def row(protocol="h3", **changes):
    return dict(dict(protocol=protocol, status=200, bytes=get.SIZE, digest=get.SHA256), **changes)


class TrustedGet(unittest.TestCase):
    def test_requires_authorized_disposable_public_group_and_a_signed_comparison(self):
        env = dict(TAOMNI_QA_BROWSER_PUBLIC="1", TAOMNI_QA_BROWSER_COMPAT="1",
                   QA_GROUP="linux-public-h3", GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted",
                   GITHUB_EVENT_NAME="workflow_dispatch", TAOMNI_QA_BROWSER_COMPAT_STAGE="/package",
                   TAOMNI_QA_BROWSER_CHROME="/chrome")
        self.assertTrue(trial.allowed(env))
        for key in env:
            self.assertFalse(trial.allowed({k: v for k, v in env.items() if k != key}))
        for key in ("TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                    "QA_BROWSER_RELEASE_SHA", "TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "SSL_CERT_FILE", "SSL_CERT_DIR"):
            self.assertFalse(trial.allowed(dict(env, **{key: "prior"})))
        path, = (ROOT / "qa-ui-auto-tests/cases").glob(trial.CASE + "-*.testcase.yaml")
        doc = yaml.safe_load(path.read_bytes())
        self.assertEqual(validate_contract(doc, require_review=True), [])
        self.assertEqual(doc["fixtures"], ["reset_db", "browser_public_h3"])
        self.assertEqual([step["assert_browser_public_h3"] for step in doc["steps"]
                          if "assert_browser_public_h3" in step], ["installed", "trusted_get", "closed", "complete"])

    def test_wrong_protocol_wrong_bytes_or_response_cannot_pass(self):
        self.assertTrue(get.reduce_rows([row("h2"), row()])["passed"])
        self.assertFalse(get.reduce_rows([row("http/1.1"), "failed", row("h2")])["passed"])
        for invalid in ([], [row("CONNECT")], [row(status=204)], [row(status=200.0)], [row(bytes=True)],
                        [row(digest="")], [row(bytes=0)], [row(extra=1)], [row(), row()], ["invalid"],
                        ["failed"] * (get.ATTEMPTS + 1)):
            with self.subTest(invalid=invalid), self.assertRaises(StepError):
                get.reduce_rows(invalid)

    def test_one_document_one_same_origin_result_without_redirect_or_code_execution(self):
        origin = get.Origin()
        self.addCleanup(origin.close)
        path = urlsplit(origin.address).path

        def request(method, suffix="", host=origin.host, site=origin.origin):
            connection = http.client.HTTPConnection(origin.host, timeout=3)
            try:
                connection.request(method, path + suffix,
                                        body=json.dumps([row()]) if method == "POST" else None,
                                        headers={"Host": host, "Origin": site, "Content-Type": "application/json"})
                r = connection.getresponse()
                return r.status, r.getheader("Content-Security-Policy"), r.read()
            finally:
                connection.close()

        self.assertEqual(request("POST", "/result")[0], 409)
        self.assertEqual(request("GET", host="other.invalid")[0], 403)
        status, policy, body = request("GET")
        self.assertEqual(status, 200)
        self.assertIn("connect-src 'self' " + get.URL, policy)
        self.assertNotIn(b"<script src=", body)
        for term in ('credentials:"omit"', 'redirect:"error"', 'integrity:"sha256-', 'method:"GET"',
                     "entry.nextHopProtocol", "entry.transferSize", "entry.workerStart", "entry.decodedBodySize"):
            self.assertIn(term, body.decode())
        self.assertEqual(request("GET")[0], 404)
        self.assertEqual(request("POST", "/result", site="null")[0], 403)
        self.assertEqual(request("POST", "/result")[0], 204)
        self.assertEqual(request("POST", "/result")[0], 409)
        self.assertTrue(origin.read()["passed"])

    def test_require_both_packet_directions_from_the_vendor_supervisor(self):
        proof = dict(namespaceSdk=False, trafficOrder=trial.TRAFFIC,
                     inbound=[0] * len(trial.TRAFFIC), outbound=[0] * len(trial.TRAFFIC))
        receipt = dict(platform="linux-x86_64", evidence=proof)
        for key in ("inbound", "outbound"):
            with self.assertRaises(StepError):
                trial.packets(receipt)
            proof[key][trial.TRAFFIC.index("quic")] = 1
        self.assertEqual(trial.packets(receipt), {"inbound": 1, "outbound": 1})
        proof["namespaceSdk"] = True
        with self.assertRaises(StepError):
            trial.packets(receipt)
