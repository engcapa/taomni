"""An isolated HTTP/3 GET cannot be satisfied by TCP, CONNECT or an unsigned body."""
import base64
import http.client
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from urllib.parse import urlsplit

import yaml

from native_build import ROOT
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.fixtures import browser_public_h3 as trial
from qa_ui_auto.fixtures.browser_compat import trusted_get as get
from qa_ui_auto.fixtures.browser_compat.package import stock_desktop
from qa_ui_auto.steps import StepError


def row(protocol="h3", **changes):
    return dict(dict(protocol=protocol, status=200, bytes=get.SIZE, digest=get.SHA256), **changes)


class TrustedGet(unittest.TestCase):
    def test_requires_authorized_disposable_public_group_and_a_signed_comparison(self):
        env = dict(TAOMNI_QA_BROWSER_PUBLIC="1", TAOMNI_QA_BROWSER_COMPAT="1",
                   QA_GROUP="linux-public-h3", GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted",
                   GITHUB_EVENT_NAME="workflow_dispatch", TAOMNI_QA_BROWSER_COMPAT_STAGE="/package",
                   TAOMNI_QA_BROWSER_CHROME="/chrome")
        self.assertTrue(trial.allowed(env, "Linux"))
        for key in env:
            self.assertFalse(trial.allowed({k: v for k, v in env.items() if k != key}, "Linux"))
        for key in ("TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                    "QA_BROWSER_RELEASE_SHA", "TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "SSL_CERT_FILE", "SSL_CERT_DIR"):
            self.assertFalse(trial.allowed(dict(env, **{key: "prior"}), "Linux"))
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

    def test_non_linux_dispatch_is_separate_and_stock_only(self):
        env = dict(TAOMNI_QA_BROWSER_PUBLIC="1", TAOMNI_QA_BROWSER_COMPAT="1", QA_GROUP="public-h3",
                   GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted", GITHUB_EVENT_NAME="workflow_dispatch",
                   TAOMNI_QA_BROWSER_COMPAT_STAGE="/package", TAOMNI_QA_BROWSER_CHROME="/chrome")
        for name in ("Windows", "Darwin"):
            self.assertTrue(trial.allowed(env, name))
            for key in env:
                self.assertFalse(trial.allowed(dict(env, **{key: ""}), name))
            self.assertFalse(trial.allowed(dict(env, QA_GROUP="linux-public-h3"), name))
            for key in ("TAOMNI_QA_BROWSER_ETW", "TAOMNI_QA_BROWSER_LAB", "TAOMNI_CEF_DATAGRAM_AUTHORITIES",
                        "SSL_CERT_FILE", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "CHROMIUM_FLAGS", "https_proxy"):
                self.assertFalse(trial.allowed(dict(env, **{key: "other"}), name))
        self.assertFalse(trial.allowed(env, "Linux"))
        for runtime in get.PLATFORMS:
            self.assertEqual(stock_desktop(trial.CASE, runtime), runtime != "linux-x86_64")
            self.assertFalse(stock_desktop("TC-BV2-PUBLIC-001", runtime))
            self.assertEqual(stock_desktop("TC-BV2-COMPAT-010", runtime), runtime == "linux-x86_64")
            self.assertTrue(stock_desktop("TC-BV2-COMPAT-033", runtime))

    def test_sandbox_environment_preserves_system_discovery_without_credentials(self):
        source = dict(SystemRoot="win", WINDIR="win", TEMP="temp", LOCALAPPDATA="local", PATH="bin",
                      HTTP_PROXY="x", GH_TOKEN="x", TAOMNI_QA_BROWSER_CHROME="x", CHROME_CONFIG_HOME="x",
                      SSL_CERT_FILE="x", CHROMIUM_FLAGS="x", HOME="real", CFFIXED_USER_HOME="real")
        basic = dict(PATH="bin", HOME="scratch")
        self.assertEqual(get.chrome_environment(source, "linux-x86_64", "scratch"), basic)
        for runtime in ("darwin-x86_64", "darwin-aarch64"):
            self.assertEqual(get.chrome_environment(source, runtime, "scratch"),
                             dict(basic, CFFIXED_USER_HOME="scratch"))
        self.assertEqual(get.chrome_environment(source, "windows-x86_64", "scratch"),
                         dict(basic, SystemRoot="win", WINDIR="win", TEMP="temp", LOCALAPPDATA="local"))

    def test_only_linux_has_packet_counters_and_both_gets_still_have_to_be_h3(self):
        for runtime, kind in get.PLATFORMS.items():
            chrome = dict(get.reduce_rows([row()]), platform=kind, retired=True)
            receipt = dict(platform=runtime)
            tao = dict(get.reduce_rows([row()]), platform=runtime, nativeExit=receipt)
            if runtime == "linux-x86_64":
                receipt["evidence"] = dict(namespaceSdk=False, trafficOrder=trial.TRAFFIC,
                                           outbound=[1]*len(trial.TRAFFIC), inbound=[0]*len(trial.TRAFFIC))
                with self.assertRaises(StepError):
                    trial.comparison(runtime, chrome, tao)
                receipt["evidence"]["inbound"][trial.TRAFFIC.index("quic")] = 3
            summary = trial.comparison(runtime, chrome, tao)
            self.assertTrue(summary["passed"])
            self.assertEqual("quicPackets" in summary, runtime == "linux-x86_64")
            self.assertEqual(summary["packetEvidence"], "linux-tap" if runtime == "linux-x86_64" else "unavailable")
            for item in (chrome, tao):
                item["protocols"] = ["h2"]
                self.assertFalse(trial.comparison(runtime, chrome, tao)["passed"])
                item["protocols"] = ["h3"]
            for invalid in (dict(chrome, retired=False), dict(chrome, platform="wrong-arch")):
                with self.assertRaises(StepError):
                    trial.comparison(runtime, invalid, tao)

    def test_windows_requires_one_exit_witness_one_admission_and_no_watch_or_token_error(self):
        owner = SimpleNamespace(get_tree=Mock(), get_package=Mock(), public_rows=[{}])
        ctx = SimpleNamespace(fixture_context=owner)
        admission = dict(admitted=True, diagnostic=False)
        owner.get_tree.normal_exit.return_value = {"windowsExit": {"observed": 1, "exitCode": 0}}
        with patch.object(trial, "target", return_value="windows-x86_64"), patch.object(trial, "write"), \
                patch.object(trial, "windows_admission") as windows:
            windows.watch_failures.return_value = windows.token_denials.return_value = []
            for rows in ([], [admission, admission], [dict(admission, diagnostic=True)],
                         [dict(admission, admitted=False)]):
                windows.collect.return_value = rows
                with self.assertRaises(StepError):
                    trial.retirement(ctx, {})
            windows.collect.return_value = [admission]
            for check in (windows.watch_failures, windows.token_denials):
                check.return_value = ["failure"]
                with self.assertRaises(StepError):
                    trial.retirement(ctx, {})
                check.return_value = []
            trial.retirement(ctx, {})
            self.assertEqual(owner.public_rows[0]["nativeExit"]["windowsExit"]["exitCode"], 0)
            owner.get_tree.normal_exit.return_value["windowsExit"]["exitCode"] = 1
            with self.assertRaises(StepError):
                trial.retirement(ctx, {})

    def test_snapshot_saves_only_the_canvas_and_sanitized_identity(self):
        origin = Mock(origin="http://127.0.0.1:8888")
        origin.read.return_value = get.reduce_rows([row()])
        tree = Mock(children=[Mock()], roots={"lease": "runtime"})
        tree.proof.return_value = {"roles": [{"renderer": 1}]}
        bundle = Mock(record={"current": {"sha256": "a" * 64}})
        owner = SimpleNamespace(get_origin=origin, get_package=bundle, public_rows=[])
        image = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000140000000b4")
        view = dict(error="", frame=1, mount="secret", origin=origin.origin, document=1, loading=False,
                    transport="chromeDefault", sandbox="enabled", lease=True, tabs=1, surfaces=1,
                    width=900, height=500, colors=50, detail=1000, address=origin.origin + "/secret")
        with TemporaryDirectory() as folder, patch.object(trial.time, "sleep"), \
                patch.object(trial.public, "observe", side_effect=[
                    view, dict(view, preview=base64.b64encode(image).decode())]) as observe, \
                patch.object(trial.monitor, "sample", return_value=tree), \
                patch.object(trial.monitor, "alive", return_value=True), \
                patch.object(trial.monitor, "runtime_roots", return_value=tree.roots), \
                patch.object(trial.monitor, "discover", return_value=(tree.desktop, tree.host)):
            trial.observe_get(SimpleNamespace(case_dir=folder), owner)
            self.assertTrue(observe.call_args.kwargs["capture"])
            self.assertEqual((Path(folder) / "tao-get.png").read_bytes(), image)
            body = (Path(folder) / "tao-get.json").read_text()
            for value in ("secret", origin.origin, "preview"):
                self.assertNotIn(value, body)
