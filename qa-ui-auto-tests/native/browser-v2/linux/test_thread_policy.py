"""Every thread of an observed CEF process needs effective policy evidence."""
from __future__ import annotations

import unittest

from control import admit
from control_review import review
from test_control_admission import pending
from test_control_review import complete


def group(**changes):
    return dict(total=4, observed=4, stable=True, matchedLeader=True,
                differentNamespaces=0, privileged=0, filters=[[2, 2, 4]]) | changes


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
            for evidence in (None, {}, group(total=1025), group(observed=3), group(stable=False),
                             group(matchedLeader=False), group(total=True, observed=1, filters=[[2, 2, 1]]),
                             group(filters=[]), group(filters=[[2, 2, 3]]), group(filters=[[2, 2, True]]),
                             group(filters=[[2, 2, 1], [2, 2, 3]]), group(filters=[[2, 2, 5], [2, 3, -1]]),
                             group(filters=[[2, 2, 4, 0]]), group(filters=[[2, 3, 4]])):
                with self.subTest(host=host, evidence=evidence):
                    self.decision(host, "renderer", evidence, False)

    def test_worker_without_leader_protection_blocks_each_role(self):
        for role in ("browser", "supervisor", "renderer", "network", "gpu-process"):
            for evidence in (group(privileged=1), group(differentNamespaces=1),
                             group(filters=[[2, 1, 1], [2, 2, 3]]),
                             group(filters=[[0, 0, 1], [2, 2, 3]])):
                with self.subTest(role=role, evidence=evidence):
                    self.decision(True, role, evidence, False)

    def test_complete_census_can_include_additional_filters(self):
        for host in (False, True):
            self.decision(host, "network", group(filters=[[2, 2, 2], [2, 3, 2]]), True)
