"""Offline checks of the Windows installed observer evidence filter."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from endpoint_receipt import (
    COUNTERS, ROUTES, SERVICES, UDP_OWNERS, connection_evidence, describe, https_evidence, observation,
)


def row(**fields):
    result = dict.fromkeys(COUNTERS | UDP_OWNERS | ROUTES, 0)
    result.update(traceDrained=True, kernelNetwork=True, retired=True, tcpip=True,
                  tcpPosted=4, kernelConnects=8, kernelSends=4, observedProcesses=1)
    result.update(fields)
    if "udpOwnerMatched" not in fields:
        result["udpOwnerMatched"] = result["udpMessages"] - result["udpOwnerConflict"]
    return json.dumps(result)


def trace(engine, control=None):
    baseline = control or row(dns=2, kernelDatagrams=2, udpMessages=2, connectedDatagrams=2,
                              routeClosedQuiet=1, routeClosedSent=1)
    return "\n".join([baseline, "control 0", "ready 12", "module", row(), "engine",
                      engine, "completed 12 0 0"])


def result(text):
    return describe({"case": "TC-BV2-WIN-006"}, *observation(text, 12))


class EndpointReceipt(TestCase):
    def test_per_stream_receipts_reject_retained_counts_and_incomplete_timelines(self):
        with TemporaryDirectory() as tmp:
            root, files = Path(tmp), set()
            case = "TC-BV2-WIN-007"
            events = ["trusted", "trusted-result"]
            for phase in ("trusted", "tunneled"):
                if phase == "tunneled":
                    events.extend(["connect", "tunneled", "connect", "tunneled-result"])
                for stage in (phase, "end-" + phase):
                    path = root / f"network-{stage}.json"
                    count = events.count("connect")
                    path.write_text(json.dumps(dict(phase=stage, events=events, tunnelConnections=count,
                                                    moduleConnections=len(events) - count)), encoding="utf8")
                    files.add(path)
            self.assertEqual(connection_evidence(root, files, case), {"module": 4, "tunnel": 2})
            with self.assertRaisesRegex(ValueError, "Missing connection"):
                connection_evidence(root, files - {path}, case)
            good = json.loads(path.read_bytes())
            for change in (dict(moduleConnections=3), dict(moduleConnections=6, tunnelConnections=0),
                           dict(tunnelConnections=True), dict(events=events[:-1]), dict(phase="tunneled")):
                path.write_text(json.dumps({**good, **change}), encoding="utf8")
                with self.assertRaisesRegex(ValueError, "Incorrect"):
                    connection_evidence(root, files, case)
            path.write_text(json.dumps(dict(phase=stage, events=events)), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "Partial socket"):
                connection_evidence(root, files, case)

    def test_services_must_be_verified_and_counts_cannot_override_strict_veto(self):
        raw = trace(row(observedProcesses=36, ipv6RouteChecks=7, outside=7,
                        routeClosedQuiet=7)).splitlines()
        for i in (0, 4, 6):
            raw[i] = json.dumps({**json.loads(raw[i]), **dict.fromkeys(SERVICES, 0),
                                 "socketConnects": 12, "socketSends": 10})
        raw[6] = json.dumps({**json.loads(raw[6]), "networkServices": 6,
                             "routeServices": 6, "serviceChecks": 7})
        raw[-1] = "completed 12 0 5"
        record = {"case": "TC-BV2-WIN-006", "connections": {"module": 6, "tunnel": 0}}
        def check():
            return describe(record, *observation("\n".join(raw), 12))
        self.assertEqual(check()["gaps"], ["engine-ipv6-route-check", "strict-observer"])
        self.assertFalse(check()["strict"])
        original = raw.copy()
        for index, field, value, gap in [(6, "networkServices", 7, "network-service-coverage"),
                                         (6, "serviceChecks", 6, "unattributed-route-check"),
                                         (6, "socketConnects", 7, "engine-socket-coverage"),
                                         (4, "socketSends", 0, "host-socket-coverage"),
                                         (4, "kernelConnects", 5, "host-origin-coverage")]:
            raw[:] = original
            raw[index] = json.dumps({**json.loads(raw[index]), field: value})
            self.assertIn(gap, check()["gaps"])
        raw[:] = original
        raw[6] = json.dumps({**json.loads(raw[6]), "serviceChecks": 8})
        with self.assertRaisesRegex(ValueError, "Inconsistent network service"):
            check()
        raw[:] = original
        raw[0] = json.dumps({**json.loads(raw[0]), "socketConnects": 2})
        with self.assertRaisesRegex(ValueError, "socket controls"):
            check()

    def test_unprivileged_diagnostic_never_implies_zero_kernel_traffic(self):
        raw = trace(row(observedProcesses=36)).splitlines()
        original = raw.copy()
        for i in (0, 4, 6):
            raw[i] = json.dumps({**json.loads(raw[i]), "kernelNetwork": False,
                                 "kernelConnects": 0, "kernelSends": 0, "kernelDatagrams": 0})
        with self.assertRaisesRegex(ValueError, "kernelNetwork"):
            result("\n".join(raw))
        def diagnostic():
            return describe({"case": "TC-BV2-WIN-006"},
                            *observation("\n".join(raw), 12, diagnostic=True))
        self.assertFalse(diagnostic()["strict"])
        self.assertIn("missing-kernel-network", diagnostic()["gaps"])
        raw[6] = original[6]
        with self.assertRaisesRegex(ValueError, "Changed kernel coverage"):
            diagnostic()
        raw[6] = raw[6].replace('"kernelNetwork": true', '"kernelNetwork": false')
        with self.assertRaisesRegex(ValueError, "Unexpected counters"):
            diagnostic()
        for i in (0, 4, 6):
            raw[i] = json.dumps({k: v for k, v in json.loads(original[i]).items() if k not in ROUTES})
        self.assertEqual(result("\n".join(raw))["gaps"], ["missing-route-controls"])

    def test_trusted_and_tunneled_workers_need_verified_page_and_teardown(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            files, events, workers = set(), [], {}
            def write(name, **state):
                path = root / (name + ".json")
                path.write_text(json.dumps(state), encoding="utf8")
                files.add(path)
                return path
            write("https-restored", restored=True, certificateSha256="A" * 64)
            for phase, color in [("trusted", "56789a"), ("tunneled", "6789ab")]:
                events.extend(["trusted", "trusted-result"] if phase == "trusted"
                              else ["connect", "tunneled", "connect", "tunneled-result"])
                workers[phase] = {"dedicated": "blocked", "shared": "absent", "frame": "blocked"}
                common = dict(events=events, transportChecks=workers, udpControl=True, tabs=1, errors=0)
                write("network-" + phase, phase=phase, engineLease=True, surfaces=1, pixel=color, **common)
                closing = write("network-end-" + phase, phase="end-" + phase,
                                engineLease=False, surfaces=0, pixel=None, **common)
            self.assertEqual(https_evidence(root, files), workers)
            with self.assertRaisesRegex(ValueError, "Missing HTTPS evidence"):
                https_evidence(root, files - {closing})
            good = json.loads(closing.read_bytes())
            for change in (dict(engineLease=True), dict(events=events[:-1]), dict(udpControl=False),
                           dict(transportChecks={}), dict(errors=1), dict(pixel="6789ab")):
                closing.write_text(json.dumps({**good, **change}), encoding="utf8")
                with self.assertRaisesRegex(ValueError, "Inconsistent HTTPS"):
                    https_evidence(root, files)
            page = root / "network-trusted.json"
            original = page.read_bytes()
            for context in ("shared", "frame", "dedicated"):
                altered = json.loads(original)
                altered["transportChecks"]["trusted"][context] = "connected"
                page.write_text(json.dumps(altered), encoding="utf8")
                with self.assertRaisesRegex(ValueError, "Incomplete secure worker"):
                    https_evidence(root, files)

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
                line = json.dumps({k: v for k, v in json.loads(line).items() if k not in UDP_OWNERS | ROUTES})
            legacy.append(line)
        self.assertEqual(result("\n".join(legacy))["gaps"],
                         ["missing-udp-owner-control", "missing-route-controls"])
        with self.assertRaisesRegex(ValueError, "Mixed observer"):
            result(clean.replace(row(), legacy[4]))
