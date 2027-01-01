"""Full transcripts from the Windows-only observer, without ETW or elevation."""
import json
from unittest import TestCase

from endpoint_receipt import CURRENT, describe, watch


ENABLED = [f"provider enabled id={name}" for name in
           ("1c95126e", "bde46aea", "e53c6823", "7dd42a49", "2f07e2ee")]


def report(pid, **changes):
    values = dict.fromkeys(CURRENT, 0)
    values.update(traceDrained=True, kernelNetwork=True, retired=True, tcpip=True,
                  observedProcesses=1, tcpPosted=5, kernelSends=7, kernelConnects=6,
                  socketConnects=10, socketSends=12, tcp=18)
    values.update(changes)
    return [f"emitter={pid}", f"datagrams={values['datagramEvents']} connects=10 sends=12",
            json.dumps(values)]


def transcript(*, route=True, diagnostic=False):
    providers = ENABLED.copy()
    context = {}
    if diagnostic:
        providers[3] = "provider unavailable id=7dd42a49 code=5"
        context.update(kernelNetwork=False, kernelConnects=0, kernelSends=0)
    control = report(11, **context, dns=2, udp=6, connectedDatagrams=2, udpMessages=2,
                     kernelDatagrams=0 if diagnostic else 2, datagramEvents=6, udpOwnerMatched=2,
                     routeClosedQuiet=1, routeClosedSent=1)
    lines = [*providers, *control, "control 0"]
    for number in (33, 34):
        external = int(route and number == 34)
        lines.extend([*providers, *providers, f"ready {number}"])
        if external:
            lines.append("nonloopback pid=77 family=23 port=443 datagramSocket=1")
        engine = report(77, **context, observedProcesses=34, networkServices=6,
                        ipv6RouteChecks=external, outside=external, routeClosedQuiet=external,
                        routeServices=external, serviceChecks=external)
        lines.extend(["module", *report(66, **context), "engine", *engine,
                      f"completed {number} {5 if diagnostic else 0} {5 if diagnostic or external else 0}"])
    exit_code = 5 if diagnostic or route else 0
    return "\n".join([*lines, f"WATCH_EXIT {exit_code}", f"EXITCODE={exit_code} \n"])


class EndpointWatch(TestCase):
    def test_shared_exit_retains_the_individual_veto(self):
        clean, session = watch(transcript(route=False), 34)
        self.assertEqual(clean[2], [0, 0])
        self.assertEqual(session, {"runs": [33, 34], "exitCode": 0, "kernelNetwork": True})
        pair, session = watch(transcript(), 34)
        self.assertEqual(pair[2], [0, 5])
        self.assertEqual(session["exitCode"], 5)
        report = describe({"case": "TC-BV2-WIN-006", "installation": None}, *pair)
        self.assertEqual(report["gaps"], ["missing-installed-proof", "engine-ipv6-route-check",
                                          "strict-observer"])
        self.assertFalse(report["strict"])

    def test_reject_incomplete_session_even_if_the_requested_case_finished(self):
        raw = transcript()
        for bad in (raw.split("completed 33")[0], raw.split("ready 34")[0],
                    raw.split("WATCH_EXIT")[0], raw.split("EXITCODE=")[0],
                    raw.replace("WATCH_EXIT 5", "WATCH_EXIT 0"), raw.replace("EXITCODE=5", "EXITCODE=0"),
                    raw.replace("ready 34", "ready 33"), raw.replace("completed 34", "completed 88"),
                    raw.replace("completed 34 0 5", "completed 34 0 0"), raw + "control 0\n",
                    raw.replace("ready 34", "ready 34\nready 35"), raw + raw):
            with self.assertRaises(ValueError):
                watch(bad, 33)
        with self.assertRaisesRegex(ValueError, "Requested run missing"):
            watch(raw, 32)

    def test_summaries_cannot_replace_raw_controls_or_socket_events(self):
        raw = transcript()
        for source, replacement in [
                (ENABLED[0], ""), (ENABLED[1], ENABLED[0]), ("emitter=11\n", ""), ("emitter=66\n", ""),
                ("emitter=77", "emitter=66"), ("emitter=77", "emitter=77\nemitter=77"),
                ("pid=77", "pid=99"), ("family=23", "family=2"), ("port=443", "port=80"),
                ("datagramSocket=1", "datagramSocket=0"), ("datagrams=0", "datagrams=1"),
                ("connects=10", "connects=11"), ("sends=12", "sends=10"),
                ('"dns": 0', '"dns": 1, "dns": 0'), ('"tcp": 18', '"tcp": 0')]:
            with self.subTest(source=source), self.assertRaises(ValueError):
                watch(raw.replace(source, replacement), 33)

    def test_unprivileged_run_requires_the_real_unavailable_provider(self):
        raw = transcript(diagnostic=True)
        pair, detail = watch(raw, 33, diagnostic=True)
        self.assertEqual(pair[2], [5, 5])
        self.assertFalse(detail["kernelNetwork"])
        with self.assertRaisesRegex(ValueError, "kernelNetwork"):
            watch(raw, 33)
        for line in (ENABLED[3], "provider unavailable id=7dd42a49 code=0", ""):
            with self.assertRaises(ValueError):
                watch(raw.replace("provider unavailable id=7dd42a49 code=5", line), 33, diagnostic=True)
