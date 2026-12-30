"""Synthetic procfs observations. No real thread status or privileges are changed."""
from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import thread_evidence as threads


class TaskCensus(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.entry = Path(temp.name) / "301"
        (self.entry / "ns").mkdir(parents=True)
        for name in threads.NAMESPACES:
            (self.entry / "ns" / name).touch()
        for tid in (301, 302):
            task = self.entry / "task" / str(tid)
            (task / "ns").mkdir(parents=True)
            for name in threads.NAMESPACES:
                (task / "ns" / name).hardlink_to(self.entry / "ns" / name)
            (task / "stat").write_bytes(f"{tid} (proc ) name) S 2 ".encode() + b"0 " * 17 + b"9500\n")
        self.row = dict(pid=301, start=9500, parent=2, uidMatches=True, gidMatches=True, capable=False,
                        seccomp=2, filters=2, noNewPrivileges=True)
        self.write()
        self.write(301)

    def write(self, tid=302, **changes):
        status = dict(Pid=tid, Tgid=301, Uid=" ".join([str(os.getuid())] * 4),
                      Gid=" ".join([str(os.getgid())] * 4), NoNewPrivs=1, Seccomp=2,
                      Seccomp_filters=2, CapInh=0, CapPrm=0, CapEff=0, CapAmb=0)
        status.update(changes)
        (self.entry / "task" / str(tid) / "status").write_text(
            "".join(f"{key}: {value}\n" for key, value in status.items()))

    def check(self, *expected):
        self.row["threads"] = threads.collect(self.entry, self.row)
        self.assertEqual(threads.validate(self.row), set(expected), self.row["threads"])
        return self.row["threads"]

    def test_checks_the_actual_worker_not_just_the_group_leader(self):
        self.assertEqual(self.check()["filters"], [[2, 2, 2]])
        self.write(Seccomp_filters=3)
        self.assertEqual(self.check()["filters"], [[2, 2, 1], [2, 3, 1]])
        self.write(Seccomp_filters=1)
        self.assertEqual(self.check("thread-seccomp")["filters"], [[2, 1, 1], [2, 2, 1]])
        self.write(Seccomp=0, Seccomp_filters=0)
        self.check("thread-seccomp")
        for change in (dict(Uid=""), dict(Gid=99999), dict(NoNewPrivs=0), dict(CapEff="80"),
                       dict(CapPrm=1), dict(CapAmb=4), dict(CapInh=8)):
            self.write(**change)
            self.assertEqual(self.check("thread-privileges")["privileged"], 1)

    def test_missing_or_replaced_thread_does_not_become_a_match(self):
        self.write(Tgid=300)
        self.assertEqual(self.check("thread-coverage")["observed"], 1)
        self.write(Pid=303)
        self.check("thread-coverage")
        self.write()
        self.write(301, Seccomp_filters=1)
        self.assertFalse(self.check("thread-coverage")["matchedLeader"])
        self.write(301)
        table = threads.census(self.entry / "task")
        for after in ({}, table | {"302": (9501, 2)}, PermissionError()):
            with patch.object(threads, "census", side_effect=[table, after]):
                self.assertFalse(self.check("thread-coverage")["stable"])

    def test_changed_namespace_or_unreadable_status_blocks(self):
        task = self.entry / "task" / "302"
        name = task / "ns" / "net"
        name.unlink()
        name.touch()
        self.assertEqual(self.check("thread-namespace")["differentNamespaces"], 1)
        (task / "status").write_text("Pid: 302\n")
        self.assertEqual(self.check("thread-coverage")["observed"], 1)

    def test_exits_and_resource_limits_stay_inconclusive(self):
        with patch.object(threads, "LIMIT", 1):
            self.assertFalse(self.check("thread-coverage")["stable"])
        name = self.entry / "task" / "302" / "stat"
        name.write_bytes(name.read_bytes().replace(b") S ", b") Z "))
        self.assertFalse(self.check("thread-coverage")["stable"])
