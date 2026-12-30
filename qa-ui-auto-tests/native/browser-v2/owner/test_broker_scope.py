"""Desktop service socket refusals and an isolated kernel calibration."""
from __future__ import annotations

from contextlib import ExitStack
from copy import deepcopy
from pathlib import Path
import os
import socket
import subprocess
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "linux"))
import broker_scope as scope


def family(role, pid, group):
    base = dict(imageKnown=True, mappedExpectedCef=True, noNewPrivileges=True, capable=False,
                loaderOverride=False, identityScope="single", inheritedControl=False,
                inheritedInternal=False, controlVariable=False, seccomp=2, filters=2,
                privateNet=True, privateUser=True, privatePid=False,
                namespaceGroups=dict(net=group, pid=0, user=group),
                threads=dict(stable=True, differentNamespaces=0, total=1, observed=1, privileged=0,
                             matchedLeader=True, filters=[[2, 2, 1]]))
    return [base | dict(role=role, pid=pid, start=111, parent=3),
            base | dict(role="unknown", pid=pid+1, start=222, parent=pid, brokerHint="broker",
                        unsafeOption=False, argumentFormat="title")]


def observation():
    rows = family("gpu-process", 5, 1) + family("network", 7, 2)
    return dict(roles=rows, gaps=[], processCount=4, blockers=["unclassified-role"])


class SocketTests(unittest.TestCase):
    def test_parser(self):
        head = b"Num RefCount Protocol Flags Type St Inode Path\n"
        row = b"0000: 00000003 00000000 00000000 0005 03 100\n"
        self.assertEqual(scope.endpoints(head + row), {"socket:[100]"})
        for change in (head + row[:-1], head + row + row, b"h\n" + row, head + row * 257,
                       head + row.replace(b"03 100", b"03 0"), head + row.replace(b"03 100", b"02 100"),
                       head + row.replace(b"100\n", b"100 unused\n"), head + b"0" * 65536 + b"\n"):
            with self.assertRaises(ValueError):
                scope.endpoints(change)

    def test_refuse_ambiguous_service_or_missing_sandbox(self):
        for index, change in ((0, {"parent": 2}), (0, {"filters": 1}), (1, {"start": 52}),
                              (1, {"argumentFormat": "argv"}), (1, {"role": "renderer"}),
                              (1, {"capable": True}), (1, {"inheritedControl": True}),
                              (1, {"brokerHint": "utility-broker"}), (1, {"privateNet": False}),
                              (1, {"identityScope": "different"}), (1, {"mappedExpectedCef": False}),
                              (2, {"namespaceGroups": dict(user=2, net=1, pid=0)})):
            rows = observation()["roles"]
            rows[index].update(change)
            with self.subTest(delta=change), self.assertRaises(ValueError):
                scope.pair(rows, "gpu-process", 3, 1)
        for ppid in (5, 6):
            rows = observation()["roles"]
            with self.assertRaises(ValueError):
                scope.pair(rows + [rows[1] | dict(parent=ppid, pid=9)], "gpu-process", 3, 1)

    def test_summary_never_uses_unchecked_title(self):
        samples = [observation() for _ in range(3)]
        with patch.object(scope, "measure", side_effect=[1, 2, 1, 2, 3, OSError()]):
            run = scope.Session()
            for sample in samples:
                run.sample(sample, 3, 1)
        summary = run.observed
        self.assertEqual(summary["gpu-process"], ["split", "split", "unstable"])
        self.assertEqual(summary["network"], ["split", "split", "different"])
        data = dict(serviceSockets=summary, samples=samples, baseline={"filters": 1})
        self.assertFalse(scope.check(data, 3))
        for k in summary:
            summary[k][-1] = "split"
        self.assertTrue(scope.check(data, 3))
        for bad in ({"gaps": [{}]}, {"blockers": []}, {"processCount": 5}):
            copied = deepcopy(data)
            copied["samples"][1].update(bad)
            with self.assertRaises(ValueError):
                scope.check(copied, 3)
        samples[1]["roles"][1]["start"] += 1
        with self.assertRaises(ValueError):
            scope.check(data, 3)

    def test_no_duplicate_or_extra_endpoint(self):
        expected = frozenset(("socket:[21]", "socket:[22]"))
        for a, b in (([], [22]), ([21], [21]), ([21], [22, 22]), ([21, 22], [22])):
            handles = [[(i, f"socket:[{v}]") for i, v in enumerate(row)] for row in (a, b)]
            with patch.object(scope.control_channels, "descriptors", side_effect=handles):
                with self.assertRaises(ValueError):
                    scope.split(expected, Path("/parent"), Path("/child"))


def kernel():
    scope.require(not scope.processes() and not Path("/workspace").exists()
                  and os.getuid() > 0, "private calibration only")
    entry = Path("/proc/self")
    scope.require(not scope.table(entry), "unexpected initial socket")
    reader, writer = socket.socketpair(type=socket.SOCK_SEQPACKET)
    with reader, writer:
        reader.shutdown(socket.SHUT_WR)
        writer.shutdown(socket.SHUT_RD)
        duplicate = writer.dup()
        with ExitStack() as stack:
            def child(*handles):
                proc = stack.enter_context(subprocess.Popen(
                    ["/usr/bin/cat"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                    pass_fds=tuple(fd.fileno() for fd in handles), env={}))
                stack.callback(proc.communicate, b"", timeout=2)
                return Path("/proc") / str(proc.pid)

            service = child(writer)
            target = child(reader)
            copied = child(writer, duplicate)
            duplicate.close()
            reader.close()
            writer.close()
            current = scope.table(entry)
            scope.require(current == scope.table(target) and len(current) == 2, "unexpected footprint")
            first = scope.split(current, service, target)
            scope.require(first == scope.split(current, service, target), "changed footprint")
            with unittest.TestCase().assertRaises(ValueError):
                scope.split(current, copied, target)
            left, right = socket.socketpair(type=socket.SOCK_SEQPACKET)
            with left, right, unittest.TestCase().assertRaises(ValueError):
                scope.split(scope.table(entry), service, target)
    scope.require(not scope.table(entry), "residual socket")
    print("Verified one split pair, refused duplicate and extra endpoints, zero residue")


if __name__ == "__main__":
    if sys.argv[1:] == ["--kernel"]:
        kernel()
    else:
        unittest.main()
