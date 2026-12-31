"""Bounded, read-only observations of forked candidates in this desktop's CEF box.

The Chromium syscall broker is forked *after* the service enters its new
network namespace. It is not exec'd with an independently verified argv.
A socket footprint can corroborate the parent but never identify the
program, prove kernel peers, or grant permission to load a document.
"""
from __future__ import annotations

from pathlib import Path
import os
import re

import control_channels
import role_namespaces
import service_view
import thread_evidence
from sandbox_observer import CLIENT, PROC, processes, require


SERVICES = ("gpu-process", "network")
LIMIT = 65536
HEADER = b"Num RefCount Protocol Flags Type St Inode Path".split()
ALLOWED = ("incomplete", "different", "unstable", "split")
DIGITS = re.compile(rb"[1-9][0-9]{0,19}")


def endpoints(raw: bytes) -> frozenset[str]:
    """Count only unnamed, connected, non-listening Unix SOCK_SEQPACKET sockets."""
    require(0 < len(raw) <= LIMIT and raw.endswith(b"\n"), "oversized or partial table")
    lines = raw.splitlines()
    require(1 <= len(lines) <= 257 and lines[0].split() == HEADER, "unknown Unix socket format")
    result = set()
    for line in lines[1:]:
        fields = line.split(None, 7)
        require(len(fields) >= 7 and DIGITS.fullmatch(fields[6]) is not None, "invalid socket entry")
        if fields[4] != b"0005":
            continue
        require(len(fields) == 7 and fields[2:6] == [b"00000000", b"00000000", b"0005", b"03"],
                "unexpected sequenced socket")
        label = "socket:[" + fields[6].decode("ascii") + "]"
        require(label not in result, "repeated socket")
        result.add(label)
    return frozenset(result)


def table(entry: Path) -> frozenset[str]:
    with (entry / "net/unix").open("rb") as stream:
        return endpoints(stream.read(LIMIT + 1))


def split(known: frozenset[str], parent: Path, child: Path) -> tuple[str, str]:
    require(len(known) == 2, "not a unique pair")
    handles = []
    for process in (parent, child):
        found = [link for _, link in control_channels.descriptors(process) if link in known]
        require(len(found) == 1, "descriptor count")
        handles.append(found[0])
    require(set(handles) == known, "shared descriptor")
    return tuple(handles)


def pair(rows: list[dict], role: str, browser: int, floor: int, *,
         guarded=False, angle=False, hardware=False) -> tuple[dict, dict]:
    require(not hardware or guarded, "missing hardware guardian")
    if guarded:
        guard, service = service_view.chain(rows, role, browser, floor, angle=angle, hardware=hardware)
        rows = [r for r in rows if r is not guard]
        browser = guard["pid"]
    services = [r for r in rows if r["role"] == role]
    require(role in SERVICES and len(services) == 1 and services[0]["parent"] == browser,
            "missing service")
    parent = services[0]
    children = [r for r in rows if r["parent"] == parent["pid"]]
    require(len(children) == 1, "not a single fork")
    child = children[0]
    require(child["role"] == "unknown" and child["brokerHint"] == "broker"
            and child["argumentFormat"] == "title" and child["unsafeOption"] is False
            and child["threads"]["total"] == 1 and parent["start"] <= child["start"]
            and not any(r["parent"] == child["pid"] for r in rows), "not a broker hint")
    for item in parent, child:
        require(item["imageKnown"] is True and item["mappedExpectedCef"] is True
                and item["noNewPrivileges"] is True and item["capable"] is False
                and item["loaderOverride"] is False and item["identityScope"] == "single"
                and item["inheritedControl"] is item["inheritedInternal"] is item["controlVariable"] is False
                and item["seccomp"] == 2 and item["filters"] > floor
                and role_namespaces.valid(item) and item["privateNet"] and item["privateUser"]
                and not thread_evidence.validate(item), "unverified service")
    groups = parent["namespaceGroups"]
    require(groups == child["namespaceGroups"]
            and all(r is child or r is parent or all(r["namespaceGroups"][k] != groups[k]
                                                     for k in ("user", "net")) for r in rows),
            "unexpected service group")
    if guarded:
        require(parent is service and child["pidDepth"] == 2 and child["pidInit"] is False,
                "unexpected guardian service helper")
    return parent, child


def identity(row: dict) -> tuple:
    return row["pid"], row["start"], row["parent"]


def live(parent: dict, child: dict) -> tuple:
    """Check tree, exact installed image and namespace both sides of every fd read."""
    tasks = processes()  # refuses outside the launcher's private bwrap PID namespace
    require({pid for pid, info in tasks.items() if info[1] in (parent["pid"], child["pid"])}
            == {child["pid"]}, "changed service descendants")
    local = role_namespaces.read(PROC / "self")
    expected = Path(CLIENT).lstat()
    scopes = []
    for row in (parent, child):
        pid, start, ppid = identity(row)
        entry = PROC / str(pid)
        require(tasks[pid][:2] == (start, ppid) and tasks[pid][2] not in ("Z", "X")
                and os.path.samestat(expected, (entry / "exe").stat()), "changed service")
        scopes.append(role_namespaces.read(entry))
    require(scopes[0] == scopes[1] and all(scopes[0][key] != local[key] for key in ("net", "user")),
            "service network not private")
    return tuple(sorted(scopes[0].items()))


def measure(parent: dict, child: dict) -> tuple:
    outer = live(parent, child)
    service = PROC / str(parent["pid"])
    helper = PROC / str(child["pid"])
    first = table(service)
    ends = split(first, service, helper)
    require(first == table(helper) and ends == split(first, service, helper)
            and first == table(service) and live(parent, child) == outer, "changed socket scope")
    return identity(parent), identity(child), outer, ends


class Session:
    """Keep handles and addresses local. Emit only bounded outcomes."""
    def __init__(self):
        self.observed = {role: [] for role in SERVICES}
        self.first = {}

    def sample(self, sample: dict, browser: int, floor: int, *, angle=False):
        for role in SERVICES:
            result = "incomplete"
            try:
                if not sample["gaps"] and len(sample["roles"]) == sample["processCount"]:
                    guarded = "pidGuards" in sample
                    require(not guarded or sample["pidGuards"][role], "missing guardian")
                    family = pair(sample["roles"], role, browser, floor, guarded=guarded, angle=angle)
                    result = "different"
                    current = measure(*family)
                    result = "split" if self.first.setdefault(role, current) == current else "unstable"
            except (OSError, KeyError, ValueError, IndexError):
                pass  # Refusal remains visible. Never infer a role from missing evidence.
            self.observed[role].append(result)


def check_osr_services(data: dict, browser: int) -> None:
    """Never credit the supplemental service filter as Chromium's own."""
    osr = data["mode"] in ("windowless", "cpu-view")
    require(len(data["samples"]) == 3, "missing service samples")
    for sample in data["samples"]:
        require(("earlyGpuRequest" in sample) == osr, "wrong GPU startup scope")
        if not osr:
            continue
        require(sample["earlyGpuRequest"] is True and not sample["gaps"],
                "incomplete GPU startup evidence")
        floor = data["baseline"]["filters"]
        for role in SERVICES:
            require(sample["pidGuards"][role] is True, "missing service guardian")
            service, helper = pair(sample["roles"], role, browser, floor, guarded=True,
                                   angle=data["mode"] == "windowless")
            for row in (service, helper):
                require(row["filters"] >= floor + 2, "missing independent service filter")


def check(data: dict, browser: int) -> bool:
    summary = data["serviceSockets"]
    require(summary.keys() == set(SERVICES) and len(data["samples"]) == 3, "missing socket scope")
    for role in SERVICES:
        values = summary[role]
        require(isinstance(values, list) and len(values) == 3 and all(x in ALLOWED for x in values),
                "invalid socket observations")
        previous = None
        for value, sample in zip(values, data["samples"], strict=True):
            if value != "split":
                continue
            require(not sample["gaps"] and len(sample["roles"]) == sample["processCount"]
                    and "unclassified-role" in sample["blockers"], "missing broker refusal")
            guarded = "pidGuards" in sample
            require(not guarded or sample["pidGuards"][role], "no live guardian")
            family = pair(sample["roles"], role, browser, data["baseline"]["filters"], guarded=guarded,
                          angle=data.get("mode") == "windowless")
            current = [identity(r) + (r["namespaceGroups"],) for r in family]
            require(previous is None or previous == current, "changed service family")
            previous = current
    return all(values == ["split"] * 3 for values in summary.values())
