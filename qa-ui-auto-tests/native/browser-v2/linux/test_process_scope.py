"""The controller may diagnose a refused child, never authorize a failed launch."""

import os
from pathlib import Path
import signal
import unittest

from control import admit
from control_history import descendant_exit, exit_hint
from control_review import review
from role_namespaces import refusals
from test_control_admission import pending
from test_control_review import complete
from thread_evidence import identity, leader_scope


def status(pid=5, parent=3):
    return {b"Pid": str(pid).encode(), b"Tgid": str(pid).encode(), b"PPid": str(parent).encode(),
            b"NSpid": b"5\t1", b"NStgid": b"5\t1",
            **dict.fromkeys((b"CapInh", b"CapPrm", b"CapEff", b"CapAmb"), b"0")}


class Scope(unittest.TestCase):
    def test_only_leader_ids_in_our_proc_and_exact_capability_sets(self):
        row = status()
        self.assertEqual(leader_scope(row, 5, 3), {"pidDepth": 2, "pidInit": True, "capabilitySet": "none"})
        row[b"CapEff"] = row[b"CapPrm"] = b"0000000000200000"
        self.assertEqual(leader_scope(row, 5, 3)["capabilitySet"], "sys-admin")
        row[b"CapInh"] = b"1"
        self.assertEqual(leader_scope(row, 5, 3)["capabilitySet"], "other")
        for key in (b"Pid", b"Tgid", b"PPid", b"NStgid", b"NSpid"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                leader_scope({**row, key: b"7"}, 5, 3)
        for pids in (b"", b"0", b"5 -1", b"5 " * 34, b"7 1"):
            with self.subTest(pids=pids), self.assertRaises(ValueError):
                leader_scope({**row, b"NSpid": pids, b"NStgid": pids}, 5, 3)

    def test_missing_inconsistent_or_changed_kernel_measurements_veto_both_phases(self):
        edits = ({"pidDepth": None}, {"pidDepth": 1}, {"pidDepth": True}, {"pidInit": 1},
                 {"capabilitySet": "sys-admin"}, {"capabilitySet": None},
                 {"pidDepth": 3}, {"pidInit": True})
        for change in edits:
            with self.subTest(change=change):
                live, archived = pending(True), complete(True)
                for report in (live, archived):
                    child = next(x for x in report["samples"][1]["roles"] if x["role"] == "network")
                    child.update(change)
                self.assertFalse(admit(live))
                self.assertTrue({"invalid-pid-scope", "changed-namespace"}.intersection(review(archived)))

    def test_one_privileged_zygote_sample_vetoes_live_and_replayed_admission(self):
        for index in range(3):
            live, archived = pending(True), complete(True)
            for report in (live, archived):
                worker = next(r for r in report["samples"][index]["roles"] if r["role"] == "zygote")
                worker.update(capable=True, capabilitySet="sys-admin")
                worker["threads"]["privileged"] = 1
            self.assertFalse(admit(live))
            self.assertTrue({"zygote:sys-admin", "zygote:unsafe", "zygote:thread-privileges"}
                            <= set(review(archived)))

    def test_one_depth_and_at_most_one_init_per_pid_namespace(self):
        first, second = [r for r in complete()["samples"][0]["roles"] if r["role"] == "zygote"]
        second["namespaceGroups"]["pid"] = first["namespaceGroups"]["pid"]
        first["pidInit"] = True
        self.assertFalse(refusals([first, second]))
        for change in ({"pidDepth": 3}, {"pidInit": True}):
            self.assertIn("invalid-pid-scope", refusals([first, {**second, **change}]))


class Exit(unittest.TestCase):
    def test_zero_malformed_and_mismatched_kernel_status_is_inconclusive(self):
        def line(word):
            fields = ["Z", "10"] + ["0"] * 17 + ["345"] + ["0"] * 29 + [str(word)]
            return ("20 (odd ) title) " + " ".join(fields)).encode()

        for word in (0, 0x7f, 0x80, -1, 1 << 16, "bad", 0x105):
            self.assertEqual(exit_hint(line(word), 20, 345, 10), "unknown")
        self.assertEqual(exit_hint(line(5), 20, 345, 10), "trap")
        self.assertEqual(exit_hint(line(5 | 128), 20, 345, 10), "trap")
        self.assertEqual(exit_hint(line(5 << 8), 20, 345, 10), "exit-5")
        for args in ((19, 345, 10), (20, 345, 11), (20, 346, 10)):
            self.assertEqual(exit_hint(line(5), *args), "unknown")

    def test_unreaped_child_hint_matches_parent_observation_and_does_not_reap(self):
        for cause, want in ((0, "exit-5"), (signal.SIGKILL, "kill")):
            child = os.fork()
            if child == 0:
                if cause:
                    os.kill(os.getpid(), cause)
                os._exit(5)
            try:
                observed = os.waitid(os.P_PID, child, os.WEXITED | os.WNOWAIT)
                self.assertEqual(observed.si_status, cause or 5)
                birth, parent, phase = identity(Path("/proc") / str(child))
                self.assertEqual(phase, "Z")
                self.assertEqual(descendant_exit(child, birth, parent), want)
                self.assertEqual(descendant_exit(child, birth + 1, parent), "unknown")
            finally:
                self.assertEqual(os.waitpid(child, 0)[0], child)
