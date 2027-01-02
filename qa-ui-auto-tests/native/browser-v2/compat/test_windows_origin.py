"""No Chrome launch or network access in these contract tests."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import windows_origin as origin
from qa_ui_auto.fixtures.browser_compat import chrome_preflight_log as log, chrome_preflight_win as win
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


class WindowsReferenceImageTests(unittest.TestCase):
    def test_ace_observation_reports_grants_without_sids_or_inherited_only_rules(self):
        ordinary, restricted = tuple(win.CAPABILITIES)[:2]
        acl = Mock()
        entries = [
            ((0, 16), 0x1200a9, ordinary), ((0, 0), 0xa0000000, restricted),
            ((0, 0), 0x1f01ff, "current-sensitive-account"),
            ((1, 0), 0x1f01ff, "S-1-15-2-1"), ((0, 8), 0x1f01ff, "S-1-15-2-2"),
            ((0, 0), 0x120089, "S-1-1-0"), ((0, 0), 0x1f01ff, "unrelated-sensitive-account"),
        ]
        acl.GetAceCount.return_value = len(entries)
        acl.GetAce.side_effect = entries.__getitem__
        self.assertEqual(win.read_execute(acl, str, "current-sensitive-account"),
                         ["chromeInstall", "currentUser", "lpacChromeInstall"])
        self.assertEqual(win.read_execute(None, str, "other"), ["nullDacl"])
        acl.GetAceCount.return_value = 257
        self.assertEqual(win.read_execute(acl, str, "other"), ["oversize"])

    def test_reference_snapshot_is_bound_to_the_verified_image_and_fixed_roles(self):
        owner = Mock()
        owner.exe.return_value = __file__
        args = [["--type=renderer"], ["--type=gpu-process"], ["--type=utility",
                "--utility-sub-type=network.mojom.NetworkService", "--sensitive=unreported"]]
        children = [Mock() for _ in args]
        for child, values in zip(children, args):
            child.exe.return_value = __file__
            child.cmdline.return_value = values
        owner.children.return_value = children
        for appcontainer, result in ((True, "networkContainer"), (False, "networkDesktop")):
            with patch("qa_ui_auto.fixtures.browser_compat.windows_identity.read_token",
                       return_value=SimpleNamespace(container=appcontainer)) as token:
                self.assertEqual(win.processes(owner, Path(__file__)), ["gpu", "network", result, "renderer"])
                token.assert_called_once_with(children[-1])
        self.assertEqual(win.processes(owner, Path(origin.__file__)), ["ownerGone"])
        self.assertEqual(win.role(args[-1] + args[0]), "other")
        self.assertEqual(win.role(["--type=utility", "--utility-sub-type=network.mojom.NetworkServiceX"]), "other")
        with patch("qa_ui_auto.fixtures.browser_compat.windows_identity.read_token",
                   side_effect=StepError("sensitive")):
            self.assertEqual(win.processes(owner, Path(__file__)), ["gpu", "network", "renderer", "unavailable"])

    @unittest.skipUnless(os.name == "nt", "read-only Windows ACL check")
    def test_current_windows_interpreter_has_an_observable_dacl(self):
        result = win.install(Path(sys.executable).resolve(strict=True))
        self.assertEqual(set(result), {"executable", "library"})
        self.assertIsInstance(result["executable"], list)


class OriginLogTests(unittest.TestCase):
    def capture(self, *events):
        names = {name: i for i, name in enumerate(sorted({name for name, _, _ in events}))}
        return json.dumps(dict(constants={"logEventTypes": names}, events=[
            dict(type=names[name], source=dict(id=source), params=params)
            for name, source, params in events]))

    def test_resolver_probe_is_not_a_failed_tcp_attempt_or_a_document_request(self):
        host = "private.bv3.example.org"
        data = self.capture(
            ("HOST_RESOLVER_MANAGER_REQUEST", 11, {"host": host, "is_speculative": True}),
            ("SOCKET_ALIVE", 12, {"source_dependency": {"id": 11}}),
            ("SOCKET_ALIVE", 14, {"source_dependency": {"id": 12}}),
            ("UDP_CONNECT", 14, {"address": "[2001:4860:4860::8888]:443"}),
            ("UDP_CONNECT", 14, {"net_error": -109}),
            ("SOCKET_CONNECT", 12, {"address": "[2001:4860:4860::8888]:443", "net_error": -109}),
            ("HOST_RESOLVER_MANAGER_IPV6_REACHABILITY_CHECK", 11, {"ipv6_available": False}),
            ("HOST_RESOLVER_MANAGER_HOSTS_HIT", 11, {"secret": "never dump DNS replies"}),
            ("UDP_CONNECT", 13, {"net_error": -105}))
        self.assertEqual(log._summary(data, host), dict(
            stages=["hosts", "ipv6Check", "resolver"], attempts=[], failures=[],
            ipv6Probe=["started", "unavailable", "unreachable"], dnsKinds=["speculative"]))

    def test_literal_http_and_https_stages_do_not_count_as_a_named_navigation(self):
        host = "private.bv3.example.org"
        url = f"http://{origin.IP}:{log.HTTP}/dont-print"
        other = f"https://[{origin.V6}]:{origin.TLS}/dont-print"
        data = self.capture(
            ("REQUEST_ALIVE", 10, {"url": url}),
            ("URL_REQUEST_START_JOB", 10, {"url": url, "request_type": "main frame"}),
            ("TCP_CONNECT_JOB_CONNECT", 11, {"source_dependency": {"id": 10}}),
            ("TCP_CONNECT_JOB_VERIFY_IP_ENDPOINT_USABLE", 11, {}),
            ("TCP_CONNECT_ATTEMPT", 11, {"address": f"{origin.IP}:{log.HTTP}"}),
            ("TCP_CONNECT_ATTEMPT", 11, {"net_error": -138}),
            ("URL_REQUEST_START_JOB", 12, {"url": other, "request_type": "main frame"}),
            ("HTTP_TRANSACTION_SEND_REQUEST", 12, {"cookie": "dont-print"}),
            ("HTTP_TRANSACTION_READ_HEADERS", 12, {"authorization": "dont-print"}),
            ("REQUEST_ALIVE", 13, {"url": other.replace("https:", "http:")}),
            ("TCP_CONNECT_ATTEMPT", 13, {"net_error": -202}))
        self.assertEqual(log._summary(data, host), dict(stages=[], failures=[], attempts=[]))
        self.assertEqual(log._summary(data, host, literal=True), dict(
            stages=["attempt", "created", "endpointUsable", "receive", "request", "send", "tcpJob"],
            attempts=["ipv4"], failures=["networkAccessDenied"], httpKinds=["main"]))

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
