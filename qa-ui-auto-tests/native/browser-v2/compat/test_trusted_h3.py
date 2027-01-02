"""The public Chrome preflight must not be satisfied by WebTransport or fallback."""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trusted_h3 as h3


def sample():
    names = [h3.CERT, h3.READY, h3.SENT, h3.REPLY, h3.DATA, h3.BAD]
    constants = dict(logEventTypes={k: i for i, k in enumerate(names)}, logSourceType={"QUIC_SESSION": 13})
    params = [{}, {}, dict(stream_id=0, headers=[
        ":authority: www.ctrip.com", ":scheme: https", ":method: GET", ":path: /",
        "x-private: never-include",
    ]), dict(stream_id=0, headers=[":status: 200"]), dict(stream_id=0, payload_length=256)]
    return dict(constants=constants, events=[
        dict(type=i, params=values, source=dict(id=42, type=13)) for i, values in enumerate(params)
    ])


class TrustedChromeTests(unittest.TestCase):
    def test_browser_fetch_never_combines_no_cors_with_forbidden_redirects(self):
        import json
        from urllib.request import build_opener, ProxyHandler
        with h3.origin() as (url, *_):
            with build_opener(ProxyHandler({})).open(url, timeout=3) as res:
                document = res.read().decode("ascii")
        options, _ = json.JSONDecoder().raw_decode(document.split("...", 1)[1])
        self.assertEqual(options, dict(mode="cors", credentials="omit", redirect="error",
                                       referrerPolicy="no-referrer", cache="no-store"))

    def test_real_request_response_and_data_on_one_verified_stream(self):
        result = h3.reduce_log(sample())
        self.assertTrue(result["passed"])
        self.assertEqual(result["sites"]["ctrip"], dict(get=1, ok=1, declaredDataBytes=256))
        self.assertNotIn("never-include", str(result))

    def test_advertising_alt_svc_and_handshake_do_not_prove_a_get(self):
        log = sample()
        log["constants"]["logEventTypes"].update(URL_REQUEST_START_JOB=6, HTTP_TRANSACTION_READ_RESPONSE_HEADERS=7)
        log["events"][2:] = [
            dict(type=6, source=dict(id=7, type=1), params=dict(url=h3.TARGETS["weather"], method="GET")),
            dict(type=7, source=dict(id=7, type=1), params=dict(headers=['Alt-Svc: h3=":443"; ma=60'])),
        ]
        proof = h3.reduce_log(log)
        self.assertFalse(proof["passed"])
        self.assertEqual(proof["attempts"]["weather"], dict(requested=1, responses=1, advertisedH3=1))

    def test_host_path_method_and_scheme_are_exact(self):
        for i, value in enumerate([":authority: www.ctrip.com.example.org", ":scheme: http",
                                   ":method: CONNECT", ":path: /other"]):
            log = sample()
            log["events"][2]["params"]["headers"][i] = value
            self.assertFalse(h3.reduce_log(log)["passed"])
        log = sample()
        log["events"][2]["params"]["headers"].append(":protocol: webtransport")
        self.assertFalse(h3.reduce_log(log)["passed"])

    def test_missing_wrong_or_stale_protocol_events_fail(self):
        for i in range(5):
            log = sample()
            log["events"].pop(i)
            self.assertFalse(h3.reduce_log(log)["passed"])
            for field in ("type", "id"):
                log = sample()
                log["events"][i]["source"][field] = 123
                self.assertFalse(h3.reduce_log(log)["passed"])
        log = sample()
        log["events"].append(dict(type=5, source=dict(id=42, type=13)))
        self.assertFalse(h3.reduce_log(log)["passed"])
        for i, key, value in ((3, "stream_id", 4), (4, "stream_id", 4), (4, "payload_length", 0),
                              (3, "headers", [":status: 302"]), (3, "headers", [":status: 403"])):
            log = sample()
            log["events"][i]["params"][key] = value
            self.assertFalse(h3.reduce_log(log)["passed"])
        log = sample()
        log["events"][3:] = reversed(log["events"][3:])
        self.assertFalse(h3.reduce_log(log)["passed"])

    def test_separate_authorization_and_scope(self):
        env = dict(GITHUB_ACTIONS="true", GITHUB_EVENT_NAME="workflow_dispatch",
                   RUNNER_ENVIRONMENT="github-hosted", QA_GROUP="trusted-h3")
        with patch.object(h3.platform, "system", return_value="Linux"):
            h3.scope(False, True, env)
            h3.scope(True, True, {})
            for field in (*env, "TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
                          "TAOMNI_QA_BROWSER_COMPAT_STAGE", "TAOMNI_CEF_DATAGRAM_AUTHORITIES"):
                with self.assertRaises(RuntimeError):
                    h3.scope(False, True, dict(env, **{field: "other"}))
            with self.assertRaises(RuntimeError):
                h3.scope(True, True, env)
            with self.assertRaises(RuntimeError):
                h3.scope(False, False, env)
            with patch.dict(h3.SITES, {"weather": "https://example.org/"}), self.assertRaises(RuntimeError):
                h3.scope(False, True, env)
