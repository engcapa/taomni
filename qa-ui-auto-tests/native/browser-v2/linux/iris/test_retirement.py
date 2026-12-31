"""A delivered signal cannot substitute for a kernel privilege transition."""
from copy import deepcopy
from unittest import TestCase
from unittest.mock import patch

from review import retirement


class Transition(TestCase):
    def setUp(self):
        self.rows = [dict(role="zygote", pid=pid, parent=pid-1, start=pid+10, pidInit=pid == 5)
                     for pid in (5, 6)]
        self.tasks = [dict(row, pidDepth=2, uidMatches=True, gidMatches=True, noNewPrivileges=True,
                           capable=False, capabilitySet="none", seccomp=2, filters=2) for row in self.rows]
        self.data = dict(baselineFilters=0, launchesComplete=1, before=dict(drmWindow=[2, 3]),
                         retirement=dict(tasks=self.tasks, issued=4, confirmed=5, hashStarted=6, hashFinished=7),
                         sealed=dict(drmWindow=[8, 9]), frameOrder=[10])

    def test_exact_init_and_worker_must_be_confined(self):
        retirement.check(self.data, self.rows)
        for index in range(2):
            for field, wrong in dict(pid=13, start=0, parent=7, filters=1, seccomp=0, capable=True,
                                     capabilitySet="sys-admin", pidDepth=1, noNewPrivileges=False,
                                     uidMatches=False, gidMatches=False).items():
                data = deepcopy(self.data)
                data["retirement"]["tasks"][index][field] = wrong
                with self.subTest(field=field, index=index), self.assertRaises(ValueError):
                    retirement.check(data, self.rows)
        with self.assertRaises(ValueError):
            retirement.validate(self.tasks[::-1], self.rows, 0)

    def test_late_confirmation_never_counts(self):
        for key, wrong in dict(issued=2, confirmed=6, hashStarted=5, hashFinished=10).items():
            data = deepcopy(self.data)
            data["retirement"][key] = wrong
            with self.assertRaises(ValueError):
                retirement.check(data, self.rows)

    @patch.object(retirement.thread_evidence, "status")
    @patch.object(retirement.thread_evidence, "census")
    def test_replaced_task_during_confirmation_fails(self, census, status):
        census.side_effect = [{"5": (15, 4)}, {"5": (18, 4)}]
        status.return_value = {}
        with self.assertRaises(ValueError):
            retirement.status(self.rows[0])
        status.assert_called_once()
