"""Offline, loopback-only review of the CEF 158 route classification."""
from copy import deepcopy
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from endpoint_receipt import describe, input_evidence, watch
from endpoint_selection import assess, review
from test_endpoint_watch import ENABLED, report, transcript


PIN = "b" * 64
HEADER = "OBSERVER_SHA256 " + PIN.upper() + "\n"


def sessions(*, route=True):
    text = HEADER + transcript().split("control 0")[0] + "control 0\n"
    for run, hosts, launches in ((81, 2, 2), (82, 1, 6), (83, 1, 2)):
        count = int(route)
        section = [*ENABLED, *ENABLED, f"ready {run}"]
        if route:
            section.append("nonloopback pid=77 family=23 port=443 datagramSocket=1")
        section.extend(["module", *report(66, observedProcesses=hosts), "engine",
                        *report(77, observedProcesses=launches * 6, networkServices=launches,
                                ipv6RouteChecks=count, outside=count, routeClosedQuiet=count,
                                routeServices=count, serviceChecks=count),
                        f"completed {run} 0 {5 if route else 0}"])
        text += "\n".join(section) + "\n"
    code = 5 if route else 0
    return text + f"WATCH_EXIT {code}\nEXITCODE={code}\n"


def records(*, route=True):
    data = sessions(route=route)
    results = []
    for run, case, count in ((81, "005", 4), (82, "006", 6), (83, "007", 4)):
        pair, control = watch(data, run, observer_hash=PIN)
        item = dict(run=run, case="TC-BV2-WIN-" + case, watch=control, trace="sample", desktop="qa",
                    installation={"pointer": "rollback"}, connections={"module": count})
        if case == "005":
            item["osInput"] = {"exactCommit": True}
        if case == "007":
            item["secureWorkers"] = {"trusted": {}, "tunneled": {}}
        results.append(describe(item, *pair))
    return results


class SelectionReview(TestCase):
    def test_only_a_complete_session_can_distinguish_source_selection_from_a_send(self):
        rows = records()
        before = deepcopy(rows)
        result = review(rows)
        self.assertEqual(rows, before)
        self.assertTrue(result["localSelectionVerified"])
        self.assertFalse(result["allObservedRunsStrict"])
        for item in result["runs"]:
            self.assertEqual(item["sourceSelection"]["finding"], "local-source-selection")
            self.assertEqual(item["processStatus"], [0, 5])
            self.assertEqual(item["gaps"], ["engine-ipv6-route-check", "strict-observer"])
        clean = review(records(route=False))
        self.assertTrue(clean["allObservedRunsStrict"])
        self.assertFalse(clean["localSelectionVerified"])
        self.assertEqual(clean["gaps"], ["source-selection-not-exercised"])

    def test_missing_evidence_and_session_mixing_are_never_accepted(self):
        good = records()
        for changed in [good[:2], good + good[:1], [good[0], good[1], good[1]]]:
            self.assertFalse(review(changed)["localSelectionVerified"])
        for index, field, value in ((0, "trace", "old"), (1, "desktop", "other"), (0, "run", 93),
                                    (1, "installation", None), (2, "installation", {"pointer": "other"}),
                                    (0, "osInput", None), (2, "secureWorkers", None),
                                    (0, "processStatus", [5, 5]), (1, "connections", None),
                                    (1, "gaps", ["engine-ipv6-route-check", "strict-observer", "extra"])):
            changed = deepcopy(good)
            changed[index][field] = value
            with self.subTest(field=field):
                self.assertFalse(review(changed)["localSelectionVerified"])

    def test_actual_transmission_unknown_identity_or_missing_controls_still_block(self):
        original = records()[1]
        for name, value in (("kernelNetwork", False), ("traceDrained", False), ("tcpip", False),
                            ("retired", False), ("observedProcesses", 0), ("kernelSends", 0),
                            ("tcpPosted", 0), ("socketSends", 0), ("kernelConnects", 1),
                            ("socketConnects", 1), ("malformed", 1), ("otherOutside", 1),
                            ("outside", 2), ("udpOwnerConflict", 1), ("udpOwnerMatched", 1),
                            ("kernelDatagrams", 1), ("connectedDatagrams", 1), ("udpMessages", 1),
                            ("datagramEvents", 1), ("dns", 1), ("routePending", 1),
                            ("routeClosedSent", 1)):
            for role in ("engine", "module"):
                item = deepcopy(original)
                item[role][name] = value
                with self.subTest(role=role, counter=name):
                    self.assertEqual(assess(item)["finding"], "unresolved")
        for key in ("routeClosedQuiet", "serviceChecks", "routeServices", "networkServices"):
            item = deepcopy(original)
            item["engine"][key] = 0
            self.assertEqual(assess(item)["finding"], "unresolved")
        for key in ("observerVerified", "kernelNetwork"):
            item = deepcopy(original)
            item["watch"][key] = False
            self.assertEqual(assess(item)["finding"], "unresolved")

    def test_observer_and_actual_route_emitters_must_agree(self):
        raw = sessions()
        for changed in (raw.replace(HEADER, ""), raw.replace(HEADER, HEADER * 2),
                        raw.replace(HEADER, "OBSERVER_SHA256 " + "C" * 64 + "\n")):
            with self.assertRaises(ValueError):
                watch(changed, 82, observer_hash=PIN)
        self.assertNotIn("observerVerified", watch(raw, 82)[1])
        # Two nominally verified services cannot share the same raw PID.
        control, runs = raw.split("control 0\n")
        changed = runs.replace("nonloopback pid=77 family=23 port=443 datagramSocket=1\n",
                               "nonloopback pid=77 family=23 port=443 datagramSocket=1\n" * 2)
        for key in ("ipv6RouteChecks", "outside", "routeClosedQuiet", "routeServices", "serviceChecks"):
            changed = changed.replace(f'"{key}": 1,', f'"{key}": 2,')
            changed = changed.replace(f'"{key}": 1}}', f'"{key}": 2}}')
        with self.assertRaisesRegex(ValueError, "service identities"):
            watch(control + "control 0\n" + changed, 82, observer_hash=PIN)

    def test_input_proof_must_include_exact_composition_clear_and_restore(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            path = root / "cef-windows-os-input.json"
            common = dict(clicks=1, started=1, ends=1, committed=1, correct=True, updates=5,
                          trustedInput=True, trustedUpdate=True)
            data = dict(passed=True, layoutRestored=True, latin=True, keyPairs=10,
                        os_pointer_inputs_accepted=2,
                        committed=dict(**common, keys=7, color=[109, 228, 171, 255]),
                        observed=dict(**common, keys=10, color=[21, 57, 83, 255]))
            path.write_text(json.dumps(data), encoding="utf-8")
            self.assertTrue(input_evidence(root, {path})["exactCommit"])
            with self.assertRaises(ValueError):
                input_evidence(root, set())
            for change in (dict(layoutRestored=False), dict(latin=False), dict(keyPairs=9),
                           dict(committed={**data["committed"], "correct": False}),
                           dict(observed=data["committed"]), dict(os_pointer_inputs_accepted=0)):
                path.write_text(json.dumps({**data, **change}), encoding="utf-8")
                with self.assertRaises(ValueError):
                    input_evidence(root, {path})
