"""A seal only counts on the original, completely observed process family."""
from copy import deepcopy
import unittest

import build_owner
import fixed_zygote
import zygote_scope
from test_zygote_scope import sample


class Retirement(unittest.TestCase):
    def setUp(self):
        before = sample()
        self.original = fixed_zygote.generation(zygote_scope.family(before, 3, 1))
        self.after = deepcopy(before)
        self.after["blockers"] = ["zygote:seccomp"]
        for row in self.after["roles"][:2]:
            row.update(capabilitySet="none", capable=False, filters=3)
            row["threads"].update(privileged=0, filters=[[2, 3, 1]])

    def test_retired_tasks_never_satisfy_the_original_startup_observation(self):
        self.assertEqual(len(fixed_zygote.retired(self.after, 3, 1, self.original)), 3)
        with self.assertRaises(ValueError):
            zygote_scope.family(self.after, 3, 1)
        with self.assertRaises(ValueError):
            fixed_zygote.retired(sample(), 3, 1, self.original)

    def test_generation_capability_and_coverage_cannot_be_substituted(self):
        for index, change in ((1, dict(capable=True, capabilitySet="sys-admin")),
                              (0, dict(filters=2)), (1, dict(filters=2)), (1, dict(start=12)),
                              (2, dict(start=19)), (2, dict(pid=7)), (1, dict(threads={})),
                              (1, dict(inheritedControl=True)), (0, dict(identityScope="different"))):
            current = deepcopy(self.after)
            current["roles"][index].update(change)
            with self.subTest(index=index, change=change), self.assertRaises(ValueError):
                fixed_zygote.retired(current, 3, 1, self.original)
        for bad in (dict(blockers=[]), dict(blockers=["zygote:seccomp", "process-churn"]),
                    dict(blockers=["zygote:seccomp", "zygote:sys-admin"]), dict(gaps=[{}]), dict(processCount=5)):
            with self.assertRaises(ValueError):
                fixed_zygote.retired(self.after | bad, 3, 1, self.original)
