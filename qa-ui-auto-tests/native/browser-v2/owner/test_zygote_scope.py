"""Observation of a nested lineage never removes the launch veto."""
from contextlib import ExitStack
from copy import deepcopy
import os
import unittest

import build_owner
import zygote_scope as scope


def row(pid, parent, *, init=False, leaf=False):
    privileged = not init and not leaf
    level = 3 if leaf else 2
    return dict(pid=pid, parent=parent, start=pid + 10, role="renderer" if leaf else "zygote",
                argumentFormat="title", unsafeOption=False, capabilitySet="sys-admin" if privileged else "none",
                capable=privileged, privateNet=True, privatePid=True, privateUser=True,
                namespaceGroups=dict(pid=pid if leaf else 1, net=1, user=1), identityScope="single",
                pidInit=not privileged, pidDepth=level, seccomp=2, filters=level,
                imageKnown=True, mappedExpectedCef=True, noNewPrivileges=True, uidMatches=True, gidMatches=True,
                inheritedControl=False, inheritedInternal=False, controlVariable=False, loaderOverride=False,
                threads=dict(verified=True, stable=True, total=1, observed=1, privileged=int(privileged),
                             matchedLeader=True, differentNamespaces=0, filters=[[2, level, 1]]))


def sample():
    return dict(gaps=[], zygoteScope="nested", processCount=3, blockers=sorted(scope.VETO),
                roles=[row(4, 3, init=True), row(5, 4), row(6, 5, leaf=True)])


class Zygote(unittest.TestCase):
    def test_veto_required_and_capability_cannot_spread(self):
        original = sample()
        self.assertEqual(len(scope.family(original, 3, 1)), 3)
        for index, patch in ((1, dict(capabilitySet="other")), (0, dict(capable=True)),
                             (2, dict(capabilitySet="sys-admin", capable=True)), (2, dict(filters=2)),
                             (0, dict(parent=2)), (2, dict(parent=4)), (1, dict(pidDepth=3)),
                             (1, dict(inheritedInternal=True)), (1, dict(unsafeOption=True)),
                             (0, dict(identityScope="different")), (1, dict(threads={})),
                             (2, dict(namespaceGroups=dict(user=1, net=2, pid=4)))):
            data = deepcopy(original)
            data["roles"][index].update(patch)
            with self.assertRaises(ValueError):
                scope.family(data, 3, 1)
        for key in scope.VETO:
            with self.assertRaises(ValueError):
                scope.family(original | {"blockers": list(scope.VETO - {key})}, 3, 1)

    def test_replay_cannot_upgrade_gaps_or_mix_generations(self):
        data = dict(samples=[sample() for _ in range(3)], baseline=dict(filters=1))
        self.assertEqual(scope.replay(data, 3), 3)
        data["samples"][1]["zygoteScope"] = "unavailable"
        self.assertEqual(scope.replay(data, 3), 2)
        data["samples"][2]["roles"][0]["start"] -= 1
        with self.assertRaises(ValueError):
            scope.replay(data, 3)
        data["samples"][2]["zygoteScope"] = "safe"
        with self.assertRaises(ValueError):
            scope.replay(data, 3)

    def test_kernel_type_and_cleanup_without_entering_any_namespace(self):
        with ExitStack() as stack:
            names = scope.Names(stack)
            ours = names.read("self")
            for key, fd in names.read(os.getpid()).items():
                self.assertTrue(scope.same(ours[key], fd))
            self.assertFalse(scope.same(ours["user"], ours["pid"]))
            with self.assertRaises(ValueError):
                names.hold(os.dup(ours["net"]), scope.USER)
        for fd in ours.values():
            with self.assertRaises(OSError):
                os.fstat(fd)


if __name__ == "__main__":
    unittest.main()
