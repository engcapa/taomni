"""Verify that a stable lease also keeps its original supervised services."""
from __future__ import annotations

from . import monitor, posix_metrics
from .package import check


def role(proc):
    args = posix_metrics.arguments(proc) if monitor.LINUX else proc.cmdline()
    kind = monitor.classify(args)
    if monitor.LINUX and kind in ("network", "gpu"):
        # Namespace helpers keep the service argv. Require the pidfd and
        # the matching live child before counting one as a guardian.
        return posix_metrics.private_role(proc, args, kind)
    return kind


def group(tree):
    members = {}
    for proc in tree.children:
        if monitor.alive(proc):
            kind = role(proc)
            if kind in ("browser", "network", "gpu", "renderer"):
                key = monitor.process_key(proc)
                check(key not in members, "Repeated native process identity")
                members[key] = kind
    check(all(k in members.values() for k in ("browser", "network", "gpu", "renderer"))
          and all(list(members.values()).count(k) == 1 for k in ("network", "gpu")),
          "The signed browser did not provide all required services")
    return members


def hold(case, tree, *, fresh=False):
    members = group(tree)
    services = {key: role for key, role in members.items() if role != "renderer"}
    prior = getattr(case, "service_keys", {})
    if fresh:
        check(not services.keys() & prior.keys(), "A retired browser, GPU or network process was reused")
        if prior:
            drained(case)
        case.service_keys = services
        case.observed_children = {}
    else:
        check(services == prior, "A critical process was replaced under a still-active lease")
    case.observed_children.update((monitor.process_key(p), p) for p in tree.children if monitor.alive(p))
    return {"serviceBinding": monitor.redact(sorted(services.items())), "sameServices": not fresh}


def drained(case):
    check(case.observed_children and not any(map(monitor.alive, case.observed_children.values())),
          "An engine child observed in an earlier tab survived retirement")
    return {"reapedChildren": len(case.observed_children)}
