"""Closed, non-navigating Windows SDK NetworkService check."""
from __future__ import annotations

from candidate import VERSION, require
from engine_protocol import check_child_tokens, check_process_history, check_process_roles
from probe_modes import NETWORK_CHECKS, SDK_NETWORK, SDK_OFFSCREEN, SDK_SERVICE
from service_labels import NETWORK

REPLIES = 5


def check_mode(record: dict) -> None:
    require(record.get("mode") in NETWORK_CHECKS and record.get("purpose") == "sdk-blank-only"
            and record.get("releaseEligible") is False and record.get("cef") == VERSION
            and record.get("installationAccess", {}).get("capability") == "lpacChromeInstallFiles",
            "network check requires the isolated SDK installation control")


def observe_service(record: dict, members: list[dict]) -> int:
    """Check the same single network process on every independent census."""
    check_mode(record)
    lpac = record["mode"] == SDK_NETWORK
    if record["mode"] == SDK_SERVICE:
        roles = [member["role"] for member in members]
        require(roles.count("browser") == 1 and roles.count("gpu-process") <= 1
                and "renderer" not in roles, "unexpected roles in the service-only check")
        check_child_tokens(members, record["expectedNetworkSid"], lpac=False)
    else:
        check_process_roles(members, record["expectedNetworkSid"], lpac=lpac)
    check_process_history(record, members, lpac=lpac)
    history = [item for item in record["jobTimeline"]["processes"] if item.get("service") == NETWORK]
    live = next(item for item in members if item.get("service") == NETWORK)
    require(len(history) == 1 and history[0]["pid"] == live["pid"]
            and live.get("installCapability") is True
            and history[0].get("installCapability") is True
            and "installCapabilityError" not in history[0],
            "network service replaced or missing its installation capability")
    return live["pid"]


def check_complete(record: dict) -> None:
    check_mode(record)
    check_process_history(record, None, lpac=record["mode"] == SDK_NETWORK)
    events = record["events"]
    names = [event["event"] for event in events]
    require(names.count("denied metrics") <= int(record["mode"] != SDK_NETWORK),
            "unexpected metrics denial")
    if record["mode"] in SDK_OFFSCREEN:
        require(names.count("offscreen") == names.count("frame blank") == 1
                and set(record.get("offscreenFrames", {})) == {"blank"}
                and record.get("startupDirectoryIntact") is True
                and not {"frame page", "frame input", "input-ready"}.intersection(names),
                "missing or unexpected SDK frame")
    only = record["mode"] == SDK_SERVICE
    ready = "service-ready" if only else "blank"
    end = ["network-complete", "shutdown", "normal-exit"]
    if only:
        require(not {"blank", "closed", "launch renderer"}.intersection(names)
                and all(item["role"] != "renderer" for item in record["jobTimeline"]["processes"]),
                "browser activity in service-only check")
    else:
        require(names.count("launch gpu") == 1, "missing GPU launch")
        end.insert(1, "closed")
    require(names.count("launch network") == names.count(ready) == 1
            and names.count("launch gpu") <= 1 and names[-len(end):] == end
            and record.get("exitCode") == 0, "incomplete network lifecycle")
    active = events[names.index(ready) + 1:-len(end)]
    replies = [event for event in active if event["event"].startswith("network-reply ")]
    require([item["event"] for item in replies] == [f"network-reply {n}" for n in range(1, REPLIES + 1)]
            and replies[-1]["ms"] - replies[0]["ms"] >= 3800
            and not {"heartbeat-sent", "input-sent", "released", "loaded", "script-ready"}.intersection(names),
            "incomplete or unexpected network reply sequence")
    # The process has exited at this point. Do not replay its earlier census as live.
    rows = [row for row in record["jobTimeline"]["processes"] if row.get("service") == NETWORK]
    require(len(rows) == 1 and rows[0].get("exitCode") == 0 and not rows[0].get("liveAtStop")
            and record.get("networkPids") == [rows[0]["pid"]] * (REPLIES + 1),
            "network service did not finish cleanly")
