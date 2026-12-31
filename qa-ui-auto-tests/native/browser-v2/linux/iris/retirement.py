"""Read the kernel's postcondition on the original tasks before any slow driver hashing."""
from __future__ import annotations

import time

import thread_evidence
from sandbox_observer import PROC, require


def status(row):
    pid = row["pid"]
    identity = (row["start"], row["parent"])
    root = PROC / str(pid)
    first = thread_evidence.census(root / "task")
    require(first == {str(pid): identity}, "changed zygote thread or owner")
    current = thread_evidence.status(root, leader=(pid, identity[1]))
    require(thread_evidence.census(root / "task") == first, "zygote thread changed at retirement")
    return dict(pid=pid, start=identity[0], parent=identity[1], **current)


def validate(tasks, originals, floor):
    require(isinstance(tasks, list) and len(tasks) == len(originals) == 2, "missing zygote retirement")
    for task, row, init in zip(tasks, originals, (True, False), strict=True):
        require(row["role"] == "zygote" and row["pidInit"] is init
                and task["pid"] == row["pid"] and task["start"] == row["start"]
                and task["parent"] == row["parent"] and task["pidInit"] is init and task["pidDepth"] == 2
                and task["uidMatches"] is task["gidMatches"] is task["noNewPrivileges"] is True
                and task["capable"] is False and task["capabilitySet"] == "none"
                and task["seccomp"] == 2 and task["filters"] == floor + 2, "incomplete kernel retirement")


def confirm(fixed, report, issued):
    # SA_RESETHAND may clear the caught-signal bit on handler entry.
    # Require a separate kernel observation of both capability and filter
    # transitions. No signal retry or replacement on an inconclusive read.
    fixed.check(fixed.before)
    tasks = [status(row) for row in fixed.before[:2]]
    validate(tasks, fixed.before[:2], fixed.floor)
    fixed.check(fixed.before)
    report["retirement"] = dict(issued=issued, confirmed=time.monotonic_ns(), tasks=tasks)


def check(report, family):
    proof = report["retirement"]
    validate(proof["tasks"], family[:2], report["baselineFilters"])
    times = [report["launchesComplete"], report["before"]["drmWindow"][1], proof["issued"],
             proof["confirmed"], proof["hashStarted"], proof["hashFinished"],
             report["sealed"]["drmWindow"][0], report["frameOrder"][0]]
    require(all(type(t) is int and t > 0 for t in times) and all(a < b for a, b in zip(times, times[1:])),
            "late or incomplete privilege drop")
