"""A clean result label cannot replace the facts used to authorize fixture delivery."""
from __future__ import annotations

import copy
import unittest

from control import admit
from control_review import review
from test_control_review import complete, model_zygote


def pending(host):
    result = complete(host)
    n = 3 + int(host)
    result.update(phase="deciding", pongs=3, fixtureReleased=False, events=result["events"][:n],
                  timeline=result["timeline"][:n], heartbeatMs=result["heartbeatMs"][:3],
                  launchCounts=result["launchCounts"][:3], requestGuards=result["requestGuards"][:3])
    del result["frames"]["fixture"]
    return result


@model_zygote
class Admission(unittest.TestCase):
    def assert_refused(self, data, make):
        if make is pending:
            self.assertFalse(admit(data))
        else:
            self.assertTrue(review(data))

    def test_every_subprocess_must_descend_from_the_authenticated_browser(self):
        for host in (True, False):
            for make in (pending, complete):
                for parent in (2, 40, 44, 51):
                    data = make(host)
                    for sample in data["samples"]:
                        sample["roles"][-1]["parent"] = parent
                    data["history"]["processes"][-1]["parent"] = parent
                    with self.subTest(make=make.__name__, host=host, parent=parent):
                        self.assert_refused(data, make)
                data = make(host)
                for sample in data["samples"]:
                    sample["roles"][-1]["parent"] = 42
                    sample["roles"][-2]["parent"] = 44
                    sample["roles"][-3]["parent"] = 43
                for row in data["history"]["processes"][-3:]:
                    row["parent"] = {42: 43, 43: 44, 44: 42}[row["pid"]]
                self.assert_refused(data, make)

    def test_fixture_send_cannot_precede_the_last_sample(self):
        data = complete()
        data["timeline"][4]["ms"] = 340
        self.assertTrue(review(data))

    def test_clean_positive_controls_and_missing_history(self):
        for host in (True, False):
            report = pending(host)
            self.assertTrue(admit(report))
            for key in ("history", "controller", "samples", "timeline", "heartbeatMs", "owner", "baseline"):
                with self.subTest(key=key, host=host):
                    partial = copy.deepcopy(report)
                    del partial[key]
                    self.assertFalse(admit(partial))

    def test_recompute_before_writing_any_command(self):
        for host in (True, False):
            for change in [
                dict(phase="starting"), dict(fixtureReleased=True), dict(onlyLoopback=False),
                dict(controller=9), dict(owner=7), dict(pongs=3.0), dict(events=[]),
                dict(heartbeatMs=[10, 10, 3000]), dict(heartbeatMs=[10, 10]),
                dict(failure="clock"), dict(heartbeatLimitMs=5000), dict(controlLimitMs=60000),
            ]:
                with self.subTest(change=change, host=host):
                    self.assertFalse(admit({**pending(host), **change}))
            for index in range(3):
                for field, value in (("filters", 1), ("privateUser", False), ("inheritedControl", True),
                                     ("imageKnown", False), ("mappedExpectedCef", False), ("unsafeOption", True)):
                    with self.subTest(index=index, field=field, host=host):
                        data = pending(host)
                        data["samples"][index]["roles"][-1][field] = value
                        self.assertFalse(admit(data))
                for field, value in (("gaps", [{"pid": 73}]), ("processCount", 55), ("ms", 0)):
                    data = pending(host)
                    data["samples"][index][field] = value
                    self.assertFalse(admit(data))

    def test_blank_image_and_clock_must_match_live_and_archived_decisions(self):
        for host in (True, False):
            for make in (pending, complete):
                for field, value in (("owner", 3), ("observed", False), ("marker", 0), ("xid", None),
                                     ("bytes", -1), ("sha256", "")):
                    data = make(host)
                    data["frames"]["blank"][field] = value
                    with self.subTest(make=make.__name__, host=host, field=field):
                        self.assert_refused(data, make)
                data = make(host)
                data["timeline"][0]["ms"] = 440
                self.assert_refused(data, make)
                data = make(host)
                data["samples"][0]["ms"] = 100
                self.assert_refused(data, make)
            for key, value in (("owner", 13), ("xid", 70), ("x", 20), ("y", 4), ("sha256", "b" * 64)):
                data = complete(host)
                data["frames"]["fixture"][key] = value
                self.assertTrue(review(data))

    def test_do_not_trust_incomplete_or_contradictory_startup_evidence(self):
        for host in (True, False):
            for make in (pending, complete):
                for field, value in (("firstMs", 360), ("lastMs", 99), ("parent", 15), ("exit", {}),
                                     ("roleHint", "unknown"), ("serviceHint", "none"),
                                     ("unsafeSwitches", ["--no-sandbox"])):
                    data = make(host)
                    data["history"]["processes"][-1][field] = value
                    with self.subTest(make=make.__name__, host=host, field=field):
                        self.assert_refused(data, make)
                data = make(host)
                records = data["history"]["processes"]
                records.append(dict(records[-1]))
                self.assert_refused(data, make)
