"""Compare authenticated CEF launch intents with the independent Linux process samples."""
from __future__ import annotations

from collections import Counter
import re


ROLES = ("renderer", "gpu-process", "network", "storage", "audio", "decoder", "zygote")
FIELDS = (*ROLES, "other", "unsafe")
PACKET = re.compile(r"pong/([0-9a-f]{18})")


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


def refusals(result: dict, *, final: bool = False) -> set[str]:
    """Counts measure launch requests. They do not establish OS sandbox status.

    Neither syscall brokers created via fork nor a child seen entirely between
    snapshots can be identified solely from this CEF callback.
    """
    reports = result.get("launchCounts")
    expected = 4 if final and result["fixtureReleased"] else 3
    if (not isinstance(reports, list) or len(reports) < expected
            or (final and len(reports) != expected) or len(reports) > 4
            or not all(valid(item) for item in reports[:expected])):
        return {"launch-counts-missing"}
    reasons = set()
    prior = None
    for index, item in enumerate(reports[:expected]):
        if prior is not None and any(item[key] < prior[key] for key in FIELDS):
            reasons.add("decreasing-launch-count")
        if item["other"]:
            reasons.add("unknown-launch")
        if item["unsafe"]:
            reasons.add("unsafe-launch")
        if max(item.values()) == 255:
            reasons.add("launch-count-overflow")
        if index < 3 and index < len(result["samples"]):
            census = Counter(process["role"] for process in result["samples"][index]["roles"])
            for name in ROLES:
                if item[name] > census[name]:
                    reasons.add(name + ":unmatched-launch")
            # The CEF callback explicitly covers renderers and GPU processes.
            # Other children remain subject to the full kernel-side checks.
            for name in ("renderer", "gpu-process"):
                if not item[name] or item[name] != census[name]:
                    reasons.add(name + ":launch-coverage")
        prior = item
    return reasons
