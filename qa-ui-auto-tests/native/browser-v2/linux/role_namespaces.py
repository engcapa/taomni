"""Compare Linux role namespaces within one signed, offline launch."""
from __future__ import annotations

import os

from thread_evidence import NAMESPACES, namespace


FLAGS = {"pid": "privatePid", "user": "privateUser", "net": "privateNet"}
# 128 processes in each of three samples. Zero is the controller.
LIMIT = 384


def read(entry):
    return {name: namespace(entry, name) for name in NAMESPACES}


def single_mapping(raw: bytes, expected: int) -> bool:
    # procfs renders the second column in the observer's user namespace.
    # The first column is the identity *inside* the sampled namespace.
    value = str(expected).encode("ascii")
    return (0 < expected < 2 ** 32 - 1 and len(raw) < 128
            and raw.endswith(b"\n") and raw.count(b"\n") == 1
            and raw.split() == [value, value, b"1"])


def identity_scope(entry, private: bool) -> str:
    """Export a classification only. An outside UID match can hide inside root."""
    if not private:
        return "controller"
    try:
        for name, expected in (("uid_map", os.getuid()), ("gid_map", os.getgid())):
            with (entry / name).open("rb") as stream:
                if not single_mapping(stream.read(128), expected):
                    return "different"
        with (entry / "setgroups").open("rb") as stream:
            return "single" if stream.read(16) == b"deny\n" else "different"
    except OSError:
        return "unreadable"


class Membership:
    """Only run-local equality labels leave this observer, never a namespace handle."""

    def __init__(self):
        self.labels = {name: {} for name in NAMESPACES}

    def describe(self, current: dict, baseline: dict) -> dict:
        result = {}
        for name, table in self.labels.items():
            key = current[name]
            label = 0 if key == baseline[name] else table.setdefault(key, len(table) + 1)
            if label > LIMIT:
                raise ValueError("excess-namespace-count")
            result[name] = label
        return {"namespaceGroups": result, **{flag: result[key] != 0 for key, flag in FLAGS.items()}}


def valid(row: dict) -> bool:
    groups = row.get("namespaceGroups")
    return (isinstance(groups, dict) and groups.keys() == FLAGS.keys() and
            all(type(label) is int and 0 <= label <= LIMIT and row.get(FLAGS[key]) is bool(label)
                for key, label in groups.items()))


def valid_scope(row: dict) -> bool:
    # The observer's /proc reflects the launcher's PID namespace. A nested
    # task must have a longer NSpid vector as well as a different namespace.
    depth = row.get("pidDepth")
    caps = row.get("capabilitySet")
    return (type(depth) is int and 1 <= depth <= 33 and (depth > 1) is row["privatePid"]
            and type(row.get("pidInit")) is bool and (depth > 1 or not row["pidInit"])
            and caps in ("none", "sys-admin", "other") and (caps != "none") is row.get("capable"))


def refusals(rows: list[dict]) -> set[str]:
    """A service sharing an inner namespace is not isolated from its peer."""
    if not all(valid(row) for row in rows):
        return {"invalid-namespace-groups"}
    reasons = set()
    depths, initializers = {}, set()
    for row in rows:
        scope = "single" if row["privateUser"] else "controller"
        if row.get("identityScope") != scope:
            reasons.add(row["role"] + ":identity-map")
        label = row["namespaceGroups"]["pid"]
        if (not valid_scope(row) or depths.setdefault(label, row["pidDepth"]) != row["pidDepth"]
                or (row["pidInit"] and label in initializers)):
            reasons.add("invalid-pid-scope")
        elif row["pidInit"]:
            initializers.add(label)
    for service in rows:
        if service["role"] not in ("network", "gpu-process"):
            continue
        for other in rows:
            if service is other:
                continue
            for name in ("user", "net", "pid"):
                group = service["namespaceGroups"][name]
                if not group or group == other["namespaceGroups"][name]:
                    reasons.add(service["role"] + ":shared-" + name)
    return reasons
