"""Offline checks of the Windows installed observer evidence filter."""
import json
from unittest import TestCase

from endpoint_receipt import COUNTERS, UDP_OWNERS, describe, observation


def row(**fields):
    result = dict.fromkeys(COUNTERS | UDP_OWNERS, 0)
    result.update(traceDrained=True, kernelNetwork=True, retired=True, tcpip=True,
                  tcpPosted=4, kernelConnects=8, kernelSends=4, observedProcesses=1)
    result.update(fields)
    if "udpOwnerMatched" not in fields:
        result["udpOwnerMatched"] = result["udpMessages"] - result["udpOwnerConflict"]
    return json.dumps(result)


def trace(engine, control=None):
    baseline = control or row(dns=2, kernelDatagrams=2, udpMessages=2, connectedDatagrams=2)
    return "\n".join([baseline, "control 0", "ready 12", "module", row(), "engine",
                      engine, "completed 12 0 0"])


def result(text):
    return describe({"case": "TC-BV2-WIN-006"}, *observation(text, 12))


class EndpointReceipt(TestCase):
    def test_closed_quiet_route_is_diagnostic_and_never_clears_strict_failure(self):
        def lifetime(line, quiet=0, sent=0, pending=0):
            return json.dumps({**json.loads(line), "routeClosedQuiet": quiet,
                               "routeClosedSent": sent, "routePending": pending})

        raw = trace(row(observedProcesses=36, ipv6RouteChecks=1, outside=1)).splitlines()
        raw[0] = lifetime(raw[0], 1, 1)
        raw[4] = lifetime(raw[4])
        raw[6] = lifetime(raw[6], 1)
        data = result("\n".join(raw))
        self.assertEqual(data["gaps"], ["engine-ipv6-route-check"])
        self.assertFalse(data["strict"])
        for closed, sent, pending in [(0, 0, 1), (0, 1, 0), (0, 0, 0)]:
            raw[6] = lifetime(raw[6], closed, sent, pending)
            self.assertIn("engine-route-socket-mismatch", result("\n".join(raw))["gaps"])
        raw[0] = lifetime(raw[0], 0, 1)
        with self.assertRaisesRegex(ValueError, "lifetime controls"):
            result("\n".join(raw))

    def test_reject_ambiguous_runs_loss_and_missing_controls(self):
        log = trace(row(observedProcesses=37))
        self.assertTrue(result(log)["strict"])
        for other in [log + "\nready 12", log.replace("engine", "ready 13\nengine"),
                      log.replace("completed 12", "completed 42"),
                      trace(row(traceDrained=False)), trace(row(kernelNetwork=False)),
                      trace(row(), row()), trace(row(malformed=1)), trace(row(outside=1))]:
            with self.assertRaises(ValueError):
                result(other)

    def test_empty_samples_and_route_checks_cannot_override_the_veto(self):
        for change in [dict(observedProcesses=1), dict(dns=1), dict(kernelDatagrams=1),
                       dict(connectedDatagrams=1),
                       dict(udpMessages=2), dict(datagramEvents=1), dict(kernelConnects=5),
                       dict(outside=1, ipv6RouteChecks=1), dict(outside=1, otherOutside=1)]:
            observed = {"observedProcesses": 35, **change}
            self.assertFalse(result(trace(row(**observed)))["strict"])
        log = trace(row(observedProcesses=31)).replace("completed 12 0 0", "completed 12 5 0")
        self.assertEqual(result(log)["gaps"], ["strict-observer"])

    def test_listener_only_host_is_missing_evidence_even_when_the_engine_connected(self):
        log = trace(row(observedProcesses=31)).replace(row(), row(kernelConnects=0))
        report = result(log)
        self.assertFalse(report["strict"])
        self.assertEqual(report["gaps"], ["host-connection-coverage"])

    def test_owner_mismatch_and_old_headers_cannot_clear_a_udp_veto(self):
        item = row(observedProcesses=35, udpMessages=1, udpOwnerConflict=1)
        report = result(trace(item))
        self.assertFalse(report["strict"])
        self.assertEqual(report["gaps"], ["engine-dns-or-udp", "engine-udp-owner-conflict"])
        for bad in [row(udpMessages=1, udpOwnerMatched=0),
                    row(udpMessages=1, udpOwnerMatched=1, udpOwnerConflict=1)]:
            with self.assertRaisesRegex(ValueError, "owner totals"):
                result(trace(bad))
        control = row(dns=2, kernelDatagrams=2, udpMessages=2, connectedDatagrams=2,
                      udpOwnerConflict=1)
        with self.assertRaisesRegex(ValueError, "positive controls"):
            result(trace(item, control))
        clean = trace(row(observedProcesses=35))
        legacy = []
        for line in clean.splitlines():
            if line.startswith("{"):
                line = json.dumps({k: v for k, v in json.loads(line).items() if k not in UDP_OWNERS})
            legacy.append(line)
        self.assertEqual(result("\n".join(legacy))["gaps"], ["missing-udp-owner-control"])
        with self.assertRaisesRegex(ValueError, "Mixed observer"):
            result(clean.replace(row(), legacy[4]))
