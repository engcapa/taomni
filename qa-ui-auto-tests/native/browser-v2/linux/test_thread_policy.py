"""Every thread of an observed CEF process needs effective policy evidence."""
from __future__ import annotations

import unittest

from control import admit
from control_review import review
from test_control_admission import pending
from test_control_review import complete, model_zygote


def group(filters_per_task=2, **changes):
    return dict(total=4, observed=4, stable=True, matchedLeader=True,
                differentNamespaces=0, privileged=0, filters=[[2, filters_per_task, 4]]) | changes


@model_zygote
class ThreadPolicy(unittest.TestCase):
    def decision(self, host, role, evidence, valid):
        for make in (pending, complete):
            data = make(host)
            row = next(r for r in data["samples"][1]["roles"] if r["role"] == role)
            if evidence is None:
                row.pop("threads", None)
            else:
                row["threads"] = evidence
            if make is pending:
                self.assertEqual(admit(data), valid)
            else:
                self.assertEqual(not review(data), valid)

    def test_incomplete_thread_census_is_not_authority(self):
        for host in (False, True):
            # The renderer now inherits an additional filter from the signed zygote entry.
            for evidence in (None, {}, group(3, total=1025), group(3, observed=3), group(3, stable=False),
                             group(3, matchedLeader=False), group(total=True, observed=1, filters=[[2, 3, 1]]),
                             group(filters=[]), group(filters=[[2, 3, 3]]), group(filters=[[2, 3, True]]),
                             group(filters=[[2, 3, 1], [2, 3, 3]]), group(filters=[[2, 3, 5], [2, 4, -1]]),
                             group(filters=[[2, 3, 4, 0]]), group(filters=[[2, 4, 4]]),
                             group(filters=[[2, 2, 4]]), group(filters=[[2, 3, 3], [2, 2, 1]])):
                with self.subTest(host=host, evidence=evidence):
                    self.decision(host, "renderer", evidence, False)

    def test_worker_without_leader_protection_blocks_each_role(self):
        for role in ("browser", "supervisor", "renderer", "network", "gpu-process"):
            floor = 3 if role == "renderer" else 2
            for evidence in (group(floor, privileged=1), group(floor, differentNamespaces=1),
                             group(filters=[[2, floor-1, 1], [2, floor, 3]]),
                             group(filters=[[0, 0, 1], [2, floor, 3]])):
                with self.subTest(role=role, evidence=evidence):
                    self.decision(True, role, evidence, False)

    def test_complete_census_can_include_additional_filters(self):
        for host in (False, True):
            self.decision(host, "network", group(filters=[[2, 2, 2], [2, 3, 2]]), True)
            self.decision(host, "renderer", group(3), True)
