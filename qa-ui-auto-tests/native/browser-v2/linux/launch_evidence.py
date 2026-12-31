"""Compare authenticated CEF launch intents with the independent Linux process samples."""
from __future__ import annotations

from collections import Counter
import re


ROLES = ("renderer", "gpu-process", "network", "storage", "audio", "decoder", "zygote")
FIELDS = (*ROLES, "other", "unsafe")
PACKET = re.compile(r"pong/([0-9a-f]{18})[gx]")


def parse(value: str) -> dict[str, int]:
    message = PACKET.fullmatch(value)
    if not message:
        raise ValueError("missing-heartbeat")
    return dict(zip(FIELDS, bytes.fromhex(message[1]), strict=True))


def valid(row) -> bool:
    return (isinstance(row, dict) and set(row) == set(FIELDS)
            and all(type(n) is int and 0 <= n <= 255 for n in row.values()))


def observe(response: str, prior: list[dict]) -> dict:
    current = parse(response)
    if prior and any(current[key] < prior[-1][key] for key in FIELDS):
        raise ValueError("decreasing-launch-count")
    return current


def protected_tree(rows: list[dict]) -> bool:
    """Check the pinned Linux launch graph, independently of kernel policy.

    The namespace init is a child of the browser. The generic zygote
    forks from init, then launches renderer and storage. For this build
    network and GPU should be exec'd directly by the browser.
    """
    def children(role, parent):
        return [row["pid"] for row in rows if row["role"] == role and row["parent"] == parent]

    browsers = [row["pid"] for row in rows if row["role"] == "browser"]
    if len(browsers) != 1 or sum(row["role"] == "zygote" for row in rows) != 2:
        return False
    browser = browsers[0]
    init = children("zygote", browser)
    if len(init) != 1:
        return False
    zygote = children("zygote", init[0])
    if len(zygote) != 1:
        return False
    return all(row["parent"] == browser for row in rows if row["role"] in ("gpu-process", "network")) and all(
        row["parent"] == zygote[0] for row in rows if row["role"] in ("renderer", "storage")
    )


def refusals(result: dict, *, final: bool = False) -> set[str]:
    """Counts measure launch requests. They do not establish OS sandbox status.

    Neither syscall brokers created via fork nor a child seen entirely between
    snapshots can be identified solely from this CEF callback.
    """
    # A damaged post-navigation heartbeat must fail the final review, but
    # cannot alter the evidence already available when the command was sent.
    # At the live decision both streams must end exactly at the third pong.
    released = result.get("fixtureReleased")
    maximum = 4 if released is True else 3
    required = maximum if final else 3
    reasons = set()
    if type(released) is not bool:
        reasons.add("invalid-release-state")
    guards = result.get("requestGuards")
    if (not isinstance(guards, list) or not required <= len(guards) <= maximum
            or any(ready is not True for ready in guards[:required])):
        reasons.add("document-request-guard")
    reports = result.get("launchCounts")
    if (not isinstance(reports, list) or not required <= len(reports) <= maximum
            or not all(valid(item) for item in reports[:required])):
        return reasons | {"launch-counts-missing"}
    prior = None
    for index, item in enumerate(reports[:required]):
        if prior is not None and any(item[key] < prior[key] for key in FIELDS):
            reasons.add("decreasing-launch-count")
        if item["other"]:
            reasons.add("unknown-launch")
        if item["unsafe"]:
            reasons.add("unsafe-launch")
        # A single protected zygote request spawns a namespace init and
        # its zygote. Neither the request nor the count certifies them.
        if item["zygote"] != 1:
            reasons.add("zygote:launch-coverage")
        if item["network"] != 1:
            reasons.add("network:launch-coverage")
        if max(item.values()) == 255:
            reasons.add("launch-count-overflow")
        if index < 3 and index < len(result["samples"]):
            rows = result["samples"][index]["roles"]
            if not protected_tree(rows):
                reasons.add("zygote:process-tree")
            census = Counter(process["role"] for process in rows)
            for name in ROLES:
                if item[name] > census[name]:
                    reasons.add(name + ":unmatched-launch")
            # No network replacement or unobserved GPU/renderer startup.
            for name in ("renderer", "gpu-process", "network"):
                if not item[name] or item[name] != census[name]:
                    reasons.add(name + ":launch-coverage")
        prior = item
    return reasons
