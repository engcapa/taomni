"""Loss and timeout controls never acquire permission to run the CEF fixture."""
import copy
import signal
import unittest

from test_control import no_traffic
from unittest.mock import Mock, patch

from control_clock import Clock, CONTROL_MS, HEARTBEAT_MS
from control_scenarios import actions, accepted, expect_expiry, needs_blank, target_role


def result(layout, action):
    stage = "blank-and-heartbeat" if needs_blank(action) else "authenticated-startup"
    target = target_role(action)
    host = layout == "host"
    engine = 6 if host else 5
    killed = -signal.SIGKILL
    observed = 0 if action.startswith("blank-close") else 120 if target == "client" else killed
    data = dict(action=action, topology=layout, scope=stage, onlyLoopback=True,
                offlineProfile={"readOnlyFiles": 2, "hosts": "files", "desktopModules": 0},
                endProfile={"readOnlyFiles": 2, "hosts": "files", "desktopModules": 0},
                startTraffic=no_traffic(), endTraffic=no_traffic(),
                controller=4, entry=5, client=engine, target={"controller": 4, "client": engine,
                "entry": 5}[target], authenticated=True, processCount=12,
                unrelatedSurvived=True, fixtureReleased=False, residueBeforeCleanup=[], residue=[],
                exitStatuses={"4": killed, "5": killed} if target == "controller" else {"4": 0},
                proof=["accepted"] + (["engine"] if host else []) +
                      (["initialized", "blank", "pong"] if needs_blank(action) else []))
    if target != "controller":
        data["reportedExit"] = observed
    if action in ("stopped-owner-loss", "blank-stopped-owner-loss"):
        data.update(stoppedEntry=5, stoppedThreads=13)
    if "stopped-client-" in action:
        data.update(stoppedClient=engine, stoppedThreads=13)
        data["exitStatuses"][str(engine)] = killed
    if action.endswith("-stall"):
        heartbeat = action == "heartbeat-stall"
        data.update(paused=True, timeout="heartbeat-deadline" if heartbeat else "control-deadline",
                    expiryMs=HEARTBEAT_MS if heartbeat else CONTROL_MS)
    return data


class DisruptionProofs(unittest.TestCase):
    def test_each_action_needs_matching_startup_and_cleanup(self):
        for topology in ("host", "direct"):
            for scenario in actions(topology):
                data = result(topology, scenario)
                with self.subTest(topology=topology, scenario=scenario):
                    self.assertTrue(accepted(data, topology, scenario))
                    for key, variant in [
                        ("startTraffic", None), ("endTraffic", dict(no_traffic(), rxPackets=1)),
                        ("unrelatedSurvived", False), ("onlyLoopback", False), ("fixtureReleased", True),
                        ("residueBeforeCleanup", [7]), ("residue", [7]), ("authenticated", False),
                        ("exitStatuses", {}), ("target", -1), ("action", "unknown"),
                        ("proof", data["proof"] + ["fixture"]), ("proof", data["proof"][:-1]),
                        ("failure", "lost"), ("failureObservation", {}), ("scope", "unknown"), ("controller", data["client"]),
                    ]:
                        changed = copy.deepcopy(data)
                        changed[key] = variant
                        self.assertFalse(accepted(changed, topology, scenario), key)
                    if needs_blank(scenario):
                        self.assertFalse(accepted(dict(data, processCount=3), topology, scenario))
                    if scenario.endswith("-stall"):
                        for extra in (dict(paused=False), dict(expiryMs=0), dict(timeout="missing")):
                            self.assertFalse(accepted({**data, **extra}, topology, scenario))
                    if "reportedExit" in data:
                        self.assertFalse(accepted(dict(data, reportedExit=18), topology, scenario))

    def test_fixed_scenarios_and_no_direct_engine_loss(self):
        self.assertEqual(len(actions("host")), 16)
        self.assertEqual(len(actions("direct")), 10)
        self.assertNotIn("blank-engine-loss", actions("direct"))
        self.assertEqual(target_role("blank-owner-loss"), "controller")
        self.assertEqual(target_role("blank-engine-loss"), "client")
        for bad in ("", "external", "host/engine"):
            with self.assertRaises(ValueError):
                actions(bad)
        self.assertFalse(accepted({}, "direct", "engine-loss"))

    def test_stopped_owner_controls_are_additive_and_require_a_matching_stop(self):
        for topology in ("host", "direct"):
            for prefix in ("", "blank-"):
                live = prefix + "owner-loss"
                stopped = prefix + "stopped-owner-loss"
                with self.subTest(topology=topology, scope=prefix):
                    for scenario in (live, stopped):
                        self.assertIn(scenario, actions(topology))
                        self.assertEqual(target_role(scenario), "controller")
                    sample = result(topology, stopped)
                    self.assertTrue(accepted(sample, topology, stopped))
                    for field in ("stoppedThreads", "stoppedEntry"):
                        missing = dict(sample)
                        del missing[field]
                        self.assertFalse(accepted(missing, topology, stopped))
                    for field, value in [
                        ("stoppedThreads", True), ("stoppedThreads", 0), ("stoppedThreads", 1.5),
                        ("stoppedThreads", 100000), ("stoppedEntry", 4), ("stoppedEntry", 5.0),
                        ("paused", True), ("timeout", "control-deadline"), ("expiryMs", 1),
                        ("exitStatuses", {"4": -9, "5": 119}), ("exitStatuses", {"4": -9, "5": -9.0}),
                    ]:
                        self.assertFalse(accepted({**sample, field: value}, topology, stopped), field)
                    for case in (live, prefix + "entry-loss", "startup-stall", "blank-close-1"):
                        data = result(topology, case)
                        for key in ("stoppedThreads", "stoppedEntry"):
                            self.assertFalse(accepted({**data, key: sample[key]}, topology, case))
                    ordinary = result(topology, live)
                    for extra in (dict(paused=True), dict(expiryMs=0), dict(timeout="control-deadline"),
                                  dict(exitStatuses={"4": -9, "5": 119})):
                        self.assertFalse(accepted({**ordinary, **extra}, topology, live))

    def test_host_loss_must_prove_the_stopped_engine_was_reaped(self):
        for prefix in ("", "blank-"):
            for target in ("entry", "owner"):
                case = f"{prefix}stopped-client-{target}-loss"
                data = result("host", case)
                statuses = data["exitStatuses"]
                with self.subTest(case=case):
                    self.assertIn(case, actions("host"))
                    self.assertNotIn(case, actions("direct"))
                    self.assertEqual(data["target"], 5 if target == "entry" else 4)
                    self.assertTrue(accepted(data, "host", case))
                    for status in (0, 119, -9.0, None, -15, False):
                        changed = {**statuses, "6": status}
                        self.assertFalse(accepted(dict(data, exitStatuses=changed), "host", case))
                    for changes in (
                        dict(stoppedThreads=True), dict(stoppedThreads=0), dict(stoppedEntry=5),
                        dict(stoppedClient=5), dict(stoppedClient=6.0), dict(target=6),
                        dict(exitStatuses={"4": statuses["4"], "5": -9}),
                        dict(exitStatuses={"4": statuses["4"], "5": 120, "6": -9}),
                    ):
                        self.assertFalse(accepted({**data, **changes}, "host", case))
                    live = prefix + target + "-loss"
                    sample = result("host", live)
                    self.assertFalse(accepted(dict(sample, stoppedClient=6), "host", live))

    def test_require_real_deadline_and_never_send_navigation(self):
        for action in ("startup-stall", "heartbeat-stall"):
            for response in ("late", "early", "packet"):
                with self.subTest(action=action, response=response):
                    ns = 0

                    def receive(timeout):
                        nonlocal ns
                        if response == "packet":
                            return "pong"
                        if response == "late":
                            ns += int(timeout * 1e9)
                        raise TimeoutError

                    report = {}
                    with patch("control_clock.time.monotonic_ns", side_effect=lambda: ns):
                        clock = Clock(report)
                        link = Mock()
                        link.receive.side_effect = receive
                        if response == "late":
                            expiry = expect_expiry(action, link, clock)
                            self.assertEqual(expiry["expiryMs"],
                                             HEARTBEAT_MS if action == "heartbeat-stall" else CONTROL_MS)
                        else:
                            with self.assertRaises((ValueError, TimeoutError)):
                                expect_expiry(action, link, clock)
                        if action == "heartbeat-stall":
                            link.send.assert_called_once_with("ping")
                        else:
                            link.send.assert_not_called()
                        self.assertFalse(report["fixtureReleased"])
