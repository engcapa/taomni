"""Proof contracts for the stock, sandboxed, unprivileged network comparison."""
from __future__ import annotations

from pathlib import Path
import os
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_compat import monitor, stock_network as stock, windows_trace as trace
from qa_ui_auto.steps import StepError
from test_browser_compat_endpoints import row


def packet(*classes):
    return [int(key in classes) for key in stock.TRAFFIC]


class StockNetworkTests(unittest.TestCase):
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
