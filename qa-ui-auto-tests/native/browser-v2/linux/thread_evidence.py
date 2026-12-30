"""Bounded per-thread checks for a Linux QA process in the private PID namespace."""
from __future__ import annotations

from collections import Counter
from itertools import islice
import os
from pathlib import Path


LIMIT = 1024
NAMESPACES = ("pid", "net", "user")
ERRORS = (OSError, KeyError, ValueError, IndexError)


def namespace(entry: Path, name: str) -> int:
    return (entry / "ns" / name).stat().st_ino


def identity(entry: Path) -> tuple[int, int, str]:
    fields = (entry / "stat").read_bytes().rsplit(b")", 1)[1].split()
    return int(fields[19]), int(fields[1]), fields[0].decode("ascii")


def leader_scope(info: dict, pid: int, parent: int) -> dict:
    """Use only status rows from the same leader in the observer's /proc."""
    pids = [int(n) for n in info[b"NSpid"].split()]
    groups = [int(n) for n in info[b"NStgid"].split()]
    if (not 1 <= len(pids) <= 33 or pids != groups or any(n <= 0 for n in pids)
            or pids[0] != pid or int(info[b"Pid"]) != pid or int(info[b"Tgid"]) != pid
            or int(info[b"PPid"]) != parent):
        raise ValueError("unexpected-pid-scope")
    # CAP_SYS_ADMIN is bit 21 in the Linux UAPI. An exact match is a
    # diagnostic for the namespace zygote, never a privileges exception.
    sets = tuple(int(info[k], 16) for k in (b"CapInh", b"CapPrm", b"CapEff", b"CapAmb"))
    label = "none" if not any(sets) else "sys-admin" if sets == (0, 1 << 21, 1 << 21, 0) else "other"
    return {"pidDepth": len(pids), "pidInit": pids[-1] == 1, "capabilitySet": label}


def status(entry: Path, *, process: int | None = None, leader: tuple[int, int] | None = None) -> dict:
    info = {}
    for line in (entry / "status").read_bytes().splitlines():
        key, _, value = line.partition(b":")
        info[key] = value.strip()
    if process is not None and (int(info[b"Tgid"]) != process or int(info[b"Pid"]) != int(entry.name)):
        raise ValueError("unexpected-thread-owner")
    return {
        **(leader_scope(info, *leader) if leader is not None else {}),
        "uidMatches": [int(v) for v in info[b"Uid"].split()] == [os.getuid()] * 4,
        "gidMatches": [int(v) for v in info[b"Gid"].split()] == [os.getgid()] * 4,
        "capable": any(int(info[key], 16) != 0 for key in (b"CapInh", b"CapPrm", b"CapEff", b"CapAmb")),
        "noNewPrivileges": int(info[b"NoNewPrivs"]) == 1,
        "seccomp": int(info[b"Seccomp"]), "filters": int(info[b"Seccomp_filters"]),
    }


def census(root: Path) -> dict:
    with os.scandir(root) as entries:
        names = [e.name for e in islice(entries, LIMIT + 1)]
    if not 1 <= len(names) <= LIMIT or not all(name.isdecimal() for name in names):
        raise ValueError("invalid-thread-count")
    result = {}
    for name in names:
        start, parent, state = identity(root / name)
        if state in ("Z", "X"):
            raise ValueError("exited-thread")
        result[name] = (start, parent)
    return result


def collect(entry: Path, row: dict) -> dict:
    """Keep the process evidence even when a worker exits during inspection.

    Compare namespace identities, not just whether each differs from the outer
    namespace. Only totals and the filter histogram leave this observer.
    """
    root = entry / "task"
    counts = Counter()
    record = dict(total=0, observed=0, stable=False, matchedLeader=False,
                  differentNamespaces=0, privileged=0, filters=[])
    try:
        before = census(root)
        record["total"] = len(before)
        namespaces = [namespace(entry, n) for n in NAMESPACES]
        for name, stamp in sorted(before.items()):
            task = root / name
            try:
                info = status(task, process=row["pid"])
                current = [namespace(task, n) for n in NAMESPACES]
                start, parent, state = identity(task)
                if (start, parent) != stamp or state in ("Z", "X"):
                    continue
            except ERRORS:
                continue
            if int(name) == row["pid"]:
                record["matchedLeader"] = (
                    stamp == (row["start"], row["parent"]) and current == namespaces
                    and all(row[key] == value for key, value in info.items())
                )
            if not (info["uidMatches"] and info["gidMatches"] and info["noNewPrivileges"]
                    and not info["capable"]):
                record["privileged"] += 1
            if current != namespaces:
                record["differentNamespaces"] += 1
            record["observed"] += 1
            counts[info["seccomp"], info["filters"]] += 1
        record["stable"] = census(root) == before and namespaces == [namespace(entry, n) for n in NAMESPACES]
    except ERRORS:
        pass
    record["filters"] = [[mode, filters, total] for (mode, filters), total in sorted(counts.items())]
    return record


def validate(row: dict) -> set[str]:
    """Recompute the result before the first request and again on replay."""
    group = row.get("threads")
    invalid = {"thread-coverage"}
    if not isinstance(group, dict):
        return invalid
    if any(type(group.get(key)) is not int for key in ("total", "observed", "privileged", "differentNamespaces")):
        return invalid
    total = group["total"]
    bins = group.get("filters")
    if (not 1 <= total <= LIMIT or group["observed"] != total or group.get("stable") is not True
            or group.get("matchedLeader") is not True or not isinstance(bins, list) or not 1 <= len(bins) <= total):
        return invalid
    policy = row.get("seccomp"), row.get("filters")
    if not all(type(n) is int for n in policy):
        return invalid
    seen = {}
    for item in bins:
        if not (isinstance(item, list) and len(item) == 3 and all(type(n) is int for n in item)):
            return invalid
        mode, filters, count = item
        if (mode, filters) in seen or not 1 <= count <= total or filters < 0:
            return invalid
        seen[mode, filters] = count
    if policy not in seen or sum(seen.values()) != total:
        return invalid
    reasons = set()
    if group["privileged"]:
        reasons.add("thread-privileges")
    if group["differentNamespaces"]:
        reasons.add("thread-namespace")
    if any(mode != policy[0] or filters < policy[1] for mode, filters in seen):
        reasons.add("thread-seccomp")
    return reasons
