"""Inspect the namespace *owners* of an already rejected Chromium zygote.

The Linux nsfs queries here are read-only. Never enter a namespace, change
credentials, preserve handles or accept a document based on this observation.
"""
from __future__ import annotations

from array import array
from contextlib import ExitStack
import fcntl
import os
from pathlib import Path

import role_namespaces
from sandbox_observer import CLIENT, PROC, processes, require
from thread_evidence import validate

# Linux x86-64 UAPI linux/nsfs.h and linux/sched.h.
USER, PID, NET = 0x10000000, 0x20000000, 0x40000000
GET_USERNS, GET_PARENT, GET_NSTYPE, GET_OWNER_UID = range(0xB701, 0xB705)
TYPES = {"user": USER, "net": NET, "pid": PID}
OUTCOMES = ("incomplete", "unavailable", "different", "nested")
VETO = {"zygote:unsafe", "zygote:thread-privileges", "zygote:seccomp"}


class Names:
    """Only compare live namespace objects. No procfs identity leaves this context."""

    def __init__(self, stack: ExitStack):
        self.stack = stack

    def hold(self, fd: int, kind: int) -> int:
        self.stack.callback(os.close, fd)
        require(not os.get_inheritable(fd) and fcntl.ioctl(fd, GET_NSTYPE) == kind, "wrong namespace")
        return fd

    def read(self, pid: int | str) -> dict[str, int]:
        return {k: self.hold(os.open(PROC / str(pid) / "ns" / k, os.O_RDONLY | os.O_CLOEXEC), v)
                for k, v in TYPES.items()}

    def related(self, fd: int, operation: int, kind: int) -> int:
        return self.hold(fcntl.ioctl(fd, operation), kind)


def owned(fd: int) -> bool:
    value = array("I", [0])
    return (value.itemsize == 4 and fcntl.ioctl(fd, GET_OWNER_UID, value, True) == 0
            and value[0] == os.getuid() != 0)


def same(left: int, right: int) -> bool:
    return os.path.samestat(os.fstat(left), os.fstat(right))


def family(sample: dict, browser: int, floor: int) -> tuple:
    require(VETO <= set(sample["blockers"]), "missing zygote rejection")
    return _family(sample, browser, floor, retired=False)


def _family(sample: dict, browser: int, floor: int, *, retired: bool) -> tuple:
    rows = sample["roles"]
    require(not sample["gaps"] and len(rows) == sample["processCount"] <= 128
            and len({r["pid"] for r in rows}) == len(rows), "incomplete zygote observation")
    zygotes = [r for r in rows if r["role"] == "zygote"]
    require(len(zygotes) == 2, "ambiguous zygote")
    init, worker = sorted(zygotes, key=lambda r: not r["pidInit"])
    group = init["namespaceGroups"]
    require(init["pidInit"] is True and worker["pidInit"] is False
            and init["parent"] == browser and worker["parent"] == init["pid"]
            and init["start"] <= worker["start"]
            and worker["namespaceGroups"] == group
            and init["capabilitySet"] == "none" and worker["capabilitySet"] == ("none" if retired else "sys-admin"),
            "unexpected zygote shape")
    descendants = [r for r in rows if r["parent"] == worker["pid"]]
    require(any(r["role"] == "renderer" for r in descendants)
            and len({r["namespaceGroups"]["pid"] for r in descendants}) == len(descendants),
            "missing independent renderer PID groups")
    for item in [init, worker, *descendants]:
        groups = item["namespaceGroups"]
        require(role_namespaces.valid(item) and role_namespaces.valid_scope(item)
                and item["identityScope"] == "single" and all(groups.values())
                and groups["net"] == group["net"] and groups["user"] == group["user"]
                and all(item[k] is True for k in ("imageKnown", "mappedExpectedCef", "noNewPrivileges",
                                                 "uidMatches", "gidMatches"))
                and all(item[k] is False for k in ("inheritedControl", "inheritedInternal",
                                                   "controlVariable", "loaderOverride"))
                and item["seccomp"] == 2
                and validate(item) == ({"thread-privileges"} if item is worker and not retired else set()),
                "unverified zygote family")
        if item is init or item is worker:
            require(item["pidDepth"] == 2 and item["threads"]["total"] == 1
                    and item["unsafeOption"] is False and item["filters"] == floor + 1 + int(retired),
                    "unexpected zygote filter")
        else:
            require(item["role"] in ("renderer", "storage") and item["start"] >= worker["start"]
                    and item["capabilitySet"] == "none" and item["pidDepth"] == 3 and item["pidInit"]
                    and item["filters"] > floor + 1, "unexpected zygote fork")
    return init, worker, *descendants


def corroborate(names: Names, outer: dict, init: dict, worker: dict, forks: list[dict]) -> bool:
    parent = names.related(worker["user"], GET_PARENT, USER)
    # Chromium enters a second user namespace before dropping privileges.
    # The original PID and network namespaces must be owned by its parent.
    if not (all(same(init[k], worker[k]) and not same(outer[k], worker[k]) for k in TYPES)
            and owned(parent) and owned(worker["user"]) and not same(parent, outer["user"])
            and same(names.related(parent, GET_PARENT, USER), outer["user"])
            and same(names.related(worker["pid"], GET_PARENT, PID), outer["pid"])
            and all(same(names.related(worker[k], GET_USERNS, USER), parent) for k in ("pid", "net"))):
        return False
    return bool(forks) and all(
        same(fork["user"], worker["user"]) and same(fork["net"], worker["net"])
        and same(names.related(fork["pid"], GET_PARENT, PID), worker["pid"])
        and same(names.related(fork["pid"], GET_USERNS, USER), worker["user"])
        for fork in forks
    )


def unchanged(rows: tuple, handles: list[dict]) -> None:
    table = processes()
    image = Path(CLIENT).lstat()
    for row, group in zip(rows, handles, strict=True):
        pid = row["pid"]
        entry = PROC / str(pid)
        require(table[pid][:2] == (row["start"], row["parent"]) and table[pid][2] not in ("Z", "X")
                and os.path.samestat((entry / "exe").stat(), image)
                and all(os.path.samestat((entry / "ns" / k).stat(), os.fstat(fd))
                        for k, fd in group.items()), "changed zygote family")


def observe(sample: dict, browser: int, floor: int) -> str:
    try:
        rows = family(sample, browser, floor)
        with ExitStack() as stack:
            names = Names(stack)
            outer = names.read("self")
            handles = [names.read(r["pid"]) for r in rows]
            unchanged(rows, handles)
            found = corroborate(names, outer, handles[0], handles[1], handles[2:])
            unchanged(rows, handles)
        return "nested" if found else "different"
    except OSError:
        return "unavailable"
    except (KeyError, ValueError, IndexError):
        return "incomplete"


def replay(data: dict, browser: int) -> int:
    observed = 0
    initial = None
    for sample in data["samples"]:
        value = sample["zygoteScope"]
        require(value in OUTCOMES, "unexpected zygote observation")
        if value in ("nested", "different"):
            rows = family(sample, browser, data["baseline"]["filters"])
            current = [(r["pid"], r["parent"], r["start"], r["namespaceGroups"]) for r in rows[:2]]
            require(initial is None or initial == current, "changed zygote generation")
            initial = current
        observed += value == "nested"
    return observed
