"""One-way transition for the Linux fixed-tree blank test only.

Hold the original namespace objects and target pidfds. Never enter a
namespace or send anything to an unverified role. The sample before the
transition is a mandatory rejection, never a discarded warm-up.
"""
from __future__ import annotations

from contextlib import ExitStack
import os
import signal
import time

from sandbox_observer import PROC, require
import zygote_scope as scope

SIGNAL = 61


def generation(rows):
    return tuple((r["pid"], r["start"], r["parent"], r["role"], r["namespaceGroups"])
                 for r in rows)


def retired(sample, browser, floor, original):
    rows = scope._family(sample, browser, floor, retired=True)
    vetoes = {reason for reason in sample["blockers"] if reason.startswith("zygote:")}
    require(generation(rows) == original and "process-churn" not in sample["blockers"]
            and vetoes == {"zygote:seccomp"},
            "unverified retirement")
    return rows


def armed(pid):
    fields = dict(line.split(":", 1) for line in (PROC / str(pid) / "status").read_text().splitlines())
    bit = 1 << (SIGNAL - 1)
    return (int(fields["SigCgt"], 16) & bit and
            not int(fields["SigBlk"], 16) & bit and not int(fields["SigIgn"], 16) & bit)


class FixedZygote:
    def __init__(self, stack: ExitStack, browser: int, floor: int, before: dict):
        require("process-churn" not in before["blockers"] and "zygote:sys-admin" in before["blockers"],
                "unstable startup")
        self.browser = browser
        self.floor = floor
        self.names = scope.Names(stack)
        self.outer = self.names.read("self")
        self.before = scope.family(before, browser, floor)
        self.original = generation(self.before)
        self.handles = [self.names.read(r["pid"]) for r in self.before]
        self.targets = []
        for row in self.before[:2]:
            fd = os.pidfd_open(row["pid"])
            stack.callback(os.close, fd)
            require(armed(row["pid"]), "fixed tree handler absent")
            self.targets.append(fd)
        self.check(self.before)

    def check(self, rows):
        scope.unchanged(rows, self.handles)
        require(scope.corroborate(self.names, self.outer, self.handles[0], self.handles[1],
                                  self.handles[2:]), "unconfirmed namespace ownership")
        scope.unchanged(rows, self.handles)

    def seal(self):
        require(len(self.targets) == 2, "duplicate retirement request")
        self.check(self.before)
        for fd in self.targets:
            signal.pidfd_send_signal(fd, SIGNAL)
        self.targets.clear()
        deadline = time.monotonic() + .75
        while any(armed(r["pid"]) for r in self.before[:2]):
            require(time.monotonic() < deadline, "retirement timeout")
            time.sleep(.005)

    def verify(self, sample):
        require(not self.targets, "missing retirement request")
        self.check(retired(sample, self.browser, self.floor, self.original))
