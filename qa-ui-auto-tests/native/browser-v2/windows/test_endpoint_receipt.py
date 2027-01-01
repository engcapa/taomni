"""Offline checks of the Windows installed observer evidence filter."""
import json
from unittest import TestCase

from endpoint_receipt import COUNTERS, describe, observation


def row(**fields):
    result = dict.fromkeys(COUNTERS, 0)
    result.update(traceDrained=True, kernelNetwork=True, retired=True, tcpip=True,
                  tcpPosted=4, kernelConnects=8, kernelSends=4, observedProcesses=1)
    result.update(fields)
    return json.dumps(result)


def trace(engine, control=None):
    baseline = control or row(dns=2, kernelDatagrams=2, udpMessages=2, connectedDatagrams=2)
    return "\n".join([baseline, "control 0", "ready 12", "module", row(), "engine",
                      engine, "completed 12 0 0"])


def result(text):
    return describe({"case": "TC-BV2-WIN-006"}, *observation(text, 12))


class EndpointReceipt(TestCase):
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
                       dict(udpMessages=2), dict(datagramEvents=1), dict(kernelConnects=5),
                       dict(outside=1, ipv6RouteChecks=1), dict(outside=1, otherOutside=1)]:
            observed = {"observedProcesses": 35, **change}
            self.assertFalse(result(trace(row(**observed)))["strict"])
        log = trace(row(observedProcesses=31)).replace("completed 12 0 0", "completed 12 5 0")
        self.assertEqual(result(log)["gaps"], ["strict-observer"])
