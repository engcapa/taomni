"""Proof contracts for the stock, sandboxed, unprivileged network comparison."""
from __future__ import annotations

import asyncio
import errno
import json
from pathlib import Path
import os
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures import browser_compat as fixtures
from qa_ui_auto.fixtures.browser_compat import h3_lab, lab_proxy
from qa_ui_auto.fixtures.browser_compat import monitor, required, routes, stock_network as stock, windows_trace as trace
from qa_ui_auto.steps import StepError
from test_browser_compat_endpoints import row


def packet(*classes):
    return [int(key in classes) for key in stock.TRAFFIC]


class PreparationTests(unittest.TestCase):
    def test_setup_failure_survives_etw_and_other_cleanup_failures(self):
        calls = []

        def observer(case):
            def finish():
                calls.append("observer")
                case.record("windows-observer-rejected", {"reason": "no-owner"})
                raise StepError("sensitive observer output")
            case.stack.callback(finish)

        def prepare(case):
            def close():
                calls.append("listeners")
                raise TimeoutError("sensitive cleanup")
            case.stack.callback(close)
            case.stack.callback(calls.append, "service")
            case.preparation = "lab-proxies"
            raise OSError(errno.EADDRINUSE, "sensitive address")

        with (tempfile.TemporaryDirectory() as tmp,
              patch.object(fixtures, "os", SimpleNamespace(name="nt")),
              patch.object(fixtures, "Package", return_value=SimpleNamespace(descriptor={})),
              patch.object(trace, "Observation", observer), patch.object(stock, "prepare", prepare)):
            owner = SimpleNamespace(case_id="TC-BV2-COMPAT-035", case_dir=tmp)
            with self.assertRaisesRegex(StepError, "lab-proxies .*OSError.*StepError, TimeoutError") as raised:
                fixtures.Comparison(owner, 35)
            raw = (Path(tmp) / "browser-comparison.jsonl").read_text(encoding="utf-8")
            self.assertIsNone(raised.exception.__context__)
            self.assertNotIn("sensitive", raw + str(raised.exception))
            self.assertEqual(calls, ["service", "listeners", "observer"])
            rows = [json.loads(line) for line in raw.splitlines()]
            self.assertEqual([r["phase"] for r in rows], ["inputs", "windows-observer-rejected", "prepare-failed"])
            self.assertEqual(rows[-1]["result"], dict(stage="lab-proxies", failed="OSError",
                                                      reason="address-in-use", cleanup=["StepError", "TimeoutError"]))

    def test_untrusted_names_and_messages_do_not_enter_the_setup_receipt(self):
        def prepare(case):
            case.preparation = "private-stage"
            raise type("private-class", (Exception,), {})("private-text")

        with (tempfile.TemporaryDirectory() as tmp,
              patch.object(fixtures, "Package", return_value=SimpleNamespace(descriptor={})),
              patch.object(trace, "Observation"), patch.object(stock, "prepare", prepare)):
            owner = SimpleNamespace(case_id="TC-BV2-COMPAT-035", case_dir=tmp)
            with self.assertRaisesRegex(StepError, "scenario .*Exception") as raised:
                fixtures.Comparison(owner, 35)
            raw = (Path(tmp) / "browser-comparison.jsonl").read_text(encoding="utf-8")
            self.assertNotIn("private", raw + str(raised.exception))
            self.assertEqual(json.loads(raw.splitlines()[-1])["result"],
                             dict(stage="scenario", failed="Exception", cleanup=[]))

    def test_partial_origin_bind_does_not_require_a_started_h3_service_to_clean_up(self):
        asyncio.run(h3_lab.H3().stop())

    def test_service_failure_still_releases_every_listener_and_task(self):
        lab = stock.Lab.__new__(stock.Lab)
        lab.service = SimpleNamespace(stop=AsyncMock(side_effect=StepError("service veto")))
        channel = SimpleNamespace(close=AsyncMock())
        lab.channels = [channel]
        lab.proxies = SimpleNamespace(close=AsyncMock())
        lab.runners = [SimpleNamespace(cleanup=AsyncMock())]
        lab._stop_tasks = AsyncMock()
        with self.assertRaisesRegex(StepError, "service veto"):
            asyncio.run(lab.stop())
        for close in (lab.service.stop, channel.close, lab.proxies.close, lab.runners[0].cleanup, lab._stop_tasks):
            close.assert_awaited_once_with()

    def test_live_proxy_is_reported_but_cannot_hold_the_next_listener_open(self):
        async def run():
            lab = SimpleNamespace(errors=[], access=SimpleNamespace(name="lab.invalid", secure=True))
            proxy = lab_proxy.Proxies(lab)
            accepted = []
            origin = await asyncio.start_server(lambda _, writer: accepted.append(writer), "127.0.0.1", 0)
            port = origin.sockets[0].getsockname()[1]
            client = None
            try:
                for _ in range(2):
                    proxy.listeners.append(await asyncio.start_server(
                        lambda r, w: proxy.handle(r, w, "http"), "127.0.0.1", 0))
                with patch.object(lab_proxy, "IP", "127.0.0.1"), patch.object(lab_proxy, "TLS", port):
                    reader, client = await asyncio.open_connection(*proxy.listeners[0].sockets[0].getsockname())
                    client.write(f"CONNECT lab.invalid:{port} HTTP/1.1\r\n\r\n".encode())
                    await client.drain()
                    self.assertIn(b"200 Connection Established", await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), 3))
                    self.assertEqual(len(proxy.tunnels), 1)
                    self.assertFalse(lab.errors)
                    await asyncio.wait_for(proxy.close(), 3)
                self.assertTrue(all(not server.is_serving() for server in proxy.listeners))
                self.assertEqual(await asyncio.wait_for(reader.read(), 3), b"")
                self.assertEqual(lab.errors, ["Proxy tunnel survived until teardown"])
            finally:
                for server in [*proxy.listeners, origin]:
                    server.close()
                for writer in accepted + ([client] if client else []):
                    writer.close()
                    await writer.wait_closed()
                for server in [*proxy.listeners, origin]:
                    await asyncio.wait_for(server.wait_closed(), 3)

        asyncio.run(run())


class StockNetworkTests(unittest.TestCase):
    def test_offline_observation_keeps_the_live_failed_page_until_its_own_close(self):
        # Comparison.perform verifies the action prefix and dispatches the bare
        # string. Replaying the action here used to reject the expected live page.
        for number, module in ((2, routes), (34, stock)):
            plan = module.plan(number)
            index = plan.index("offline")
            action = plan[index - 1].removeprefix("!")
            proxy = SimpleNamespace(connects=["system"], tunnels={}, offline=False, refuse=True)
            lab = SimpleNamespace(proxies=proxy, rows=[], channels={}, count=lambda name: 0,
                                  service=SimpleNamespace(connections=[]), seen=lambda *_: False, healthy=Mock())
            case = SimpleNamespace(number=number, package=object(), lab=lab, payload=SimpleNamespace(active=False),
                                   cursor=0, proxy=1, active=None)
            tree = Mock()
            tree.released.return_value = True
            with (self.subTest(number=number), patch.object(stock, "identity"),
                  patch.object(stock, "retirement", return_value={}),
                  patch.object(routes, "SYSTEM_NAME", "Darwin"),
                  patch.object(routes, "runtime_roots", return_value={}) as roots,
                  patch.object(routes, "observe", return_value={"error": "network"}),
                  patch.object(routes, "sample", return_value=tree) as sample, patch.object(routes.time, "sleep")):
                self.assertEqual(module.run(case, None, action), {"refusal": False, "offline": True})
                proxy.connects.append("offline")
                roots.return_value = {"active": object()}
                result = module.run(case, None, "offline")
                self.assertEqual(result, {"reason": "offline", "bypass": False, "systemProxy": True,
                                          "controlledName": True})
                self.assertIs(case.active, tree)
                sample.assert_called_once_with(case.package)
                self.assertTrue(proxy.offline)
                self.assertEqual(plan[index:index + 3], ("offline", "closed", "!repair"))
                for premature in (action, "repair"):
                    with self.assertRaisesRegex(StepError, "Previous route still active"):
                        module.run(case, None, premature)
                self.assertTrue(proxy.offline)
                roots.return_value = {}
                with self.assertRaisesRegex(StepError, "Previous route still active"):
                    module.run(case, None, "repair")
                module.run(case, None, "closed")
                tree.released.assert_called_once_with(keep_host=True)
                self.assertIsNone(case.active)
                self.assertEqual(module.run(case, None, "repair"), {"refusal": False, "offline": False})

    def test_offline_requires_a_new_proxy_attempt_visible_error_and_no_bypass(self):
        def immediate(operation, reason, *_):
            if not operation():
                raise StepError(reason)

        for fault, reason in (("stale", "designated failing proxy"), ("no-ui", "No visible route failure"),
                              ("repaired-early", "transport outage was not armed"),
                              ("request", "bypassed a failed proxy"), ("socket", "bypassed a failed proxy")):
            proxy = SimpleNamespace(connects=["offline"], tunnels={}, offline=True, refuse=False)
            lab = SimpleNamespace(proxies=proxy, rows=[], channels={}, count=lambda name: 0)
            case = SimpleNamespace(package=object(), lab=lab, payload=None, cursor=0, proxy=1)
            if fault != "stale":
                proxy.connects.append("offline")
            if fault == "request":
                lab.rows.append({"route": "direct"})
            if fault == "socket":
                lab.channels["leak"] = True
            if fault == "repaired-early":
                proxy.offline = False
            error = "" if fault == "no-ui" else "network"
            with (self.subTest(fault=fault), patch.object(routes, "until", immediate),
                  patch.object(routes, "observe", return_value={"error": error}), patch.object(routes.time, "sleep"),
                  patch.object(routes, "sample") as sample, patch.object(routes, "verify_boundary", return_value={}),
                  self.assertRaisesRegex(StepError, reason)):
                routes.run(case, None, "offline")
            sample.assert_not_called()

    def test_interchange_of_special_packages_or_profiles_is_fatal(self):
        record = {"stockDesktop": True, "platform": "linux-x86_64"}
        with (tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {}, clear=True),
              patch.object(stock, "target", return_value=record["platform"])):
            bundle = SimpleNamespace(home=Path(home), active="current", release=False, record=record)
            case = SimpleNamespace(package=bundle, number=33)
            stock.identity(case)
            for name in ("relayDesktop", "namespaceSdk", "failureProbes", "dock", "ports", "upgrade",
                         "legacy", "mediaSource", "stockDesktop"):
                with (self.subTest(field=name), patch.dict(record, {name: name != "stockDesktop"}),
                      self.assertRaises(StepError)):
                    stock.identity(case)
            for flag in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC"):
                with self.subTest(flag=flag), patch.dict(os.environ, {flag: "1"}), self.assertRaises(StepError):
                    stock.identity(case)
            (bundle.home / "data").mkdir()
            (bundle.home / "data/.qa-restrict-fixture").touch()
            with self.assertRaises(StepError):
                stock.identity(case)

    def test_each_direction_and_each_profile_needs_its_own_packets(self):
        for number, key, required in (
                (33, None, ("webTcp",)), (34, None, ("proxy",)), (35, "h3", ("webTcp", "quic")),
                (35, "ice", ("webTcp", "ice", "rtc")), (35, "ice-relay", ("webTcp", "turn"))):
            proof = {"namespaceSdk": False, "trafficOrder": stock.TRAFFIC,
                     "outbound": packet(*required), "inbound": packet(*required)}
            receipt = {"evidence": proof}
            stock.packet_gate(number, receipt, key)
            with patch.dict(proof, {"namespaceSdk": True}), self.assertRaises(StepError):
                stock.packet_gate(number, receipt, key)
            for direction in ("outbound", "inbound"):
                for missing in required:
                    partial = packet(*(item for item in required if item != missing))
                    with (self.subTest(number=number, direction=direction, missing=missing),
                          patch.dict(proof, {direction: partial}), self.assertRaises(StepError)):
                        stock.packet_gate(number, receipt, key)
                leak = packet(*required, "webTcp" if number == 34 else "proxy")
                with patch.dict(proof, {direction: leak}), self.assertRaises(StepError):
                    stock.packet_gate(number, receipt, key)

    def test_native_case_compares_all_three_routes_and_recovers_from_each_proxy_failure(self):
        path, = (ROOT / "qa-ui-auto-tests/cases").glob("TC-BV2-COMPAT-035-*.testcase.yaml")
        data = yaml.safe_load(path.read_text(encoding="utf-8"))
        self.assertEqual(data["modes"], ["native"])
        self.assertEqual(set(data["native_platforms"]), {"Windows", "Linux", "macOS"})
        self.assertEqual(tuple(data["fixtures"]), required(35))
        steps = tuple(("!" if kind == "browser_compat_action" else "") + name
                      for step in data["steps"] for kind, name in step.items()
                      if kind in {"browser_compat_action", "assert_browser_compat"})
        self.assertEqual(steps, stock.plan(35))
        self.assertEqual(steps.count("!refuse"), 2)
        self.assertEqual(steps.count("!repair"), 2)
        self.assertEqual(steps.count("quiet"), 9)
        for req in data["verification"]["requirements"]:
            self.assertGreater(max(req["results"]), max(req["actions"]))
        for route in ("", "-http", "-socks"):
            for key in ("h3" + route, "ice" + route, "ice" + route + "-relay"):
                self.assertEqual(stock.web_route(key), route[1:] or "direct")
                start = steps.index("chrome-" + key)
                self.assertEqual(steps[start:start + 4], ("chrome-" + key, "!arm-" + key, "tao-" + key, "quiet"))

    def test_fixed_tcp_must_use_proxy_but_ice_and_turn_remain_independently_observable(self):
        for key in stock.TRANSPORTS + stock.DENIALS:
            if stock.web_route(key) == "direct":
                continue
            extra = ("turn",) if key.endswith("-relay") else ("ice", "rtc") if key.startswith("ice-") else ()
            required_packets = ("proxy", *extra)
            forbidden = ("webTcp", "quic") + (() if extra else ("ice", "turn", "rtc"))
            proof = dict(namespaceSdk=False, trafficOrder=stock.TRAFFIC,
                         outbound=packet(*required_packets), inbound=packet(*required_packets))
            stock.packet_gate(35, {"evidence": proof}, key)
            for direction in ("outbound", "inbound"):
                for channel in required_packets + forbidden:
                    invalid = set(required_packets) ^ {channel}
                    with (self.subTest(key=key, direction=direction, wrong=channel),
                          patch.dict(proof, {direction: packet(*invalid)}), self.assertRaises(StepError)):
                        stock.packet_gate(35, {"evidence": proof}, key)

    def test_windows_per_engine_proof_cannot_hide_a_fixed_route_leak_in_direct_totals(self):
        life = {key: {key: "network"} for key in stock.TRANSPORTS + stock.DENIALS}
        peers = {}
        for key in life:
            direct = stock.web_route(key) == "direct"
            peer = peers[key] = dict(owner=key, sends=2, origin=int(direct), loopback=int(not direct))
            if key == "h3":
                peer.update(h3=1, h3v6=1)
            elif key.endswith("-relay"):
                peer.update(turn=1)
            elif key.startswith("ice"):
                peer.update(stun=1, rtc=1)
        proof = {"peers": list(peers.values())}
        stock.windows_paths(proof, life)
        for key, change in (("h3-http", {"origin6": 1}), ("refused-http", {"origin": 1}),
                            ("refused-socks", {"datagrams": 1}), ("h3-socks", {"loopback": 0}),
                            ("ice-http", {"h3": 1}), ("ice-http-relay", {"turn": 0}),
                            ("ice-socks", {"rtc": 0}), ("ice-socks", {"owner": "unknown"})):
            with self.subTest(key=key, change=change), patch.dict(peers[key], change), self.assertRaises(StepError):
                stock.windows_paths(proof, life)
        with patch.dict(life["h3"], {"h3-http": "network"}), self.assertRaises(StepError):
            stock.windows_paths(proof, life)
        del life["h3-http"]
        with self.assertRaises(StepError):
            stock.windows_paths(proof, life)

    def test_every_frame_and_signal_needs_the_selected_proxy_and_its_own_tunnel(self):
        ident = "tao-ice-http"
        lab = stock.Lab.__new__(stock.Lab)
        lab.errors = []
        page = dict(task=ident, route="http", tls=True, milestone=158)
        signal = dict(page, task="offer")
        lab.rows = [dict(page, task="old", route="direct"), page, signal]
        lab.proxies = SimpleNamespace(connects=["socks", "unrelated", "http"])
        case = SimpleNamespace(lab=lab, cursor=1, previous=1)
        self.assertEqual(stock.verify_requests(case, ident, "http"), dict(route="http", tlsRequests=2, tunnels=1))
        for row, change in ((signal, {"route": "direct"}), (signal, {"tls": False}),
                            (page, {"milestone": 157}), (signal, {"task": ident})):
            with patch.dict(row, change), self.assertRaises(StepError):
                stock.verify_requests(case, ident, "http")
        for wrong in (["http"], ["http", "http", "socks"], ["http", "unrelated"]):
            with patch.object(lab.proxies, "connects", wrong), self.assertRaises(StepError):
                stock.verify_requests(case, ident, "http")

    def test_refusal_is_specific_to_the_controlled_page_and_prohibits_late_requests(self):
        lab = stock.Lab.__new__(stock.Lab)
        lab.errors, lab.rows = [], []
        lab.proxies = SimpleNamespace(refuse=True, controlled_refusals=["http"], tunnels={})
        case = SimpleNamespace(lab=lab, previous=0, cursor=0, live=None, refusals=[], lifetimes={"refused-http": {}})
        for rejected in ([], ["socks"], ["socks", "http"]):
            with patch.object(lab.proxies, "controlled_refusals", rejected), self.assertRaises(StepError):
                stock.refusal(case, None, "repair")
        with patch.object(lab, "rows", [dict(task="unexpected")]), self.assertRaises(StepError):
            stock.refusal(case, None, "repair")
        with patch.object(case, "lifetimes", {}), self.assertRaises(StepError):
            stock.refusal(case, None, "repair")
        self.assertEqual(stock.refusal(case, None, "repair"), {"route": "http", "restored": True})
        self.assertFalse(lab.proxies.refuse)
        self.assertEqual(case.refusals, ["refused-http"])

    def test_native_renderer_marker_and_tap_mapping_are_role_specific(self):
        dns = monitor.DIRECT_DNS
        marker = "--tao-native-transport"
        monitor.check_native_args([marker], "renderer", False)
        for form in ([dns], dns.split()):
            monitor.check_native_args(form, "network", True)
            for role, linux in (("network", False), ("gpu", True)):
                with self.assertRaises(StepError):
                    monitor.check_native_args(form, role, linux)
        for role, argv in (("renderer", []), ("renderer", [marker, marker]), ("gpu", [marker]),
                           ("network", [dns, dns]), ("network", dns.split()[:-1]),
                           ("network", ["--host-resolver-rules=MAP * 127.0.0.1"]),
                           ("network", ["--no-proxy-server"]), ("renderer", [marker, "--disable-quic"])):
            with self.subTest(role=role, argv=argv), self.assertRaises(StepError):
                monitor.check_native_args(argv, role, True)

    def test_windows_kernel_roles_do_not_conflate_the_three_cases(self):
        proof = trace.parse(row(), {55: (100, "network")})
        peer = proof["peers"][0]
        with self.assertRaises(StepError):
            trace.verify(proof, 35)
        peer.update(h3=3, h3v6=1, stun=2, turn=2, rtc=2)
        trace.verify(proof, 35)
        for key in ("h3", "h3v6", "stun", "turn", "rtc"):
            replacement = "h3" if key != "h3" else "h3v6"
            with (self.subTest(missing=key),
                  patch.dict(peer, {key: 0, replacement: peer[replacement] + peer[key]}),
                  self.assertRaises(StepError)):
                trace.verify(proof, 35)
        peer.update(h3=0, h3v6=0, stun=0, turn=0, rtc=0, datagrams=0)
        proof["summary"].update(datagrams=0, udpMessages=0, matched=0)
        trace.verify(proof, 33)
        with self.assertRaises(StepError):
            trace.verify(proof, 34)
        peer.update(loopback=9, origin=0, origin6=0)
        trace.verify(proof, 34)
        with self.assertRaises(StepError):
            trace.verify(proof, 33)


if __name__ == "__main__":
    unittest.main()
