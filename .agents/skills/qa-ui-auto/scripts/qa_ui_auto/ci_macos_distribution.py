"""Place the existing macOS entries on unprivileged full-run machines."""
from __future__ import annotations

from .linux_profiles import LINUX_PROFILES


def allocation_ids(row):
    """Match the checkout and upload order on the actual runner."""
    native = [row]
    if "next_pair" in row:
        native.append(row["next_pair"])
    if row.get("browsers_first"):
        previews = [p["followup"] for p in native]
        if "followup" in previews[0]:
            previews.append(previews[0]["followup"])
        return [item["id"] for item in previews + native]
    return [item["id"] for p in native for item in (p, p.get("followup")) if item]


def balance_previews(plan, assignments):
    """Split the two-host plan only on full ARM64 runs with four Linux desktops.

    In run 52654666955 the second runner finished 1h39m after the first.
    Move one preview from each to a separate consumer of the same runtime.
    It runs the previews before its signed native entry, giving the signer
    time to publish the required packages without occupying a waiting Mac.
    """
    if (not assignments or plan.get("macos_runner") not in {"macos-15", "macos-26"}
            or set(plan.get("linux_profiles", ())) != LINUX_PROFILES.keys()):
        return assignments
    producer, peer = assignments
    first = producer.copy()
    first_preview = first.pop("followup")
    second = peer.copy()
    third = second.pop("next_pair").copy()
    second_preview = third["followup"]
    if any(p["workers"] != 2 for p in (first_preview, second_preview, second["followup"])):
        return assignments
    third["browsers_first"] = True
    third["followup"] = dict(first_preview, followup=second_preview, additional_preview=True)

    result = first, second, third
    before = allocation_ids(producer) + allocation_ids(peer)
    after = [name for machine in result for name in allocation_ids(machine)]
    if len(set(after)) != 8 or sorted(after) != sorted(before):
        raise ValueError("the ARM64 workers must retain every original entry exactly once")
    seconds = {row["id"]: row["estimated_seconds"] for row in plan["entries"]}
    for machine, reserve in zip(result, (3600, 0, 0), strict=True):
        names = allocation_ids(machine)
        # Reserve an hour for build and setup on the producer, and leave
        # a further hour before the six-hour job limit on every machine.
        if reserve + sum(seconds[name] for name in names) > 5 * 3600:
            return assignments
        machine["allocation_label"] = " + ".join(names)
    return result
