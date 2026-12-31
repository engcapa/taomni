"""Reconcile offline Linux evidence with the live checks before reporting success."""
from __future__ import annotations

import hashlib
import math
import re
from pathlib import Path
import struct

from control_diagnostics import refusals
from control_history import no_child_usage
from control_clock import CONTROL_MS, HEARTBEAT_MS
import launch_evidence
import offline_traffic
import offline_profile
from mapped_system import consistent
from sandbox_observer import blockers, require
from x11_surface import HEIGHT, WIDTH


def milliseconds(value, limit):
    return type(value) in (float, int) and math.isfinite(value) and 0 <= value < limit


def recorded_history(history: dict, rows: list[dict], last_ms: float) -> bool:
    """Every final process must have a single consistent startup identity."""
    records = history["processes"]
    if (history.get("continuousObservation") is not False
            or not milliseconds(history.get("maxObservedGapMs"), CONTROL_MS)
            or type(history["snapshots"]) is not int or len(records) != len(rows)):
        return False
    index = {(item["pid"], item["start"]): item for item in records}
    if len(index) != len(records):
        return False
    for row in rows:
        item = index.get((row["pid"], row["start"]))
        if (not item or "exit" in item or item.get("unsafeSwitches")
                or type(item.get("lastSample")) is not int or item["lastSample"] != history["snapshots"]
                or not no_child_usage(item.get("childUsage"))):
            return False
        first, last = item.get("firstMs"), item.get("lastMs")
        if (not milliseconds(first, CONTROL_MS) or not milliseconds(last, CONTROL_MS)
                or first > last or last > last_ms
                or item.get("parent") != row["parent"] or item.get("roleHint") != row["role"]
                or item.get("serviceHint") != row["serviceSandbox"]):
            return False
    return True


def valid_frame(frame: dict, marker: bool) -> bool:
    return (frame.get("observed") is True and frame.get("marker") is marker
            and all(type(frame.get(k)) is int for k in ("owner", "xid", "x", "y", "bytes"))
            and frame["owner"] > 2 and frame["xid"] > 0 and frame["bytes"] > 0
            and isinstance(frame.get("sha256"), str) and re.fullmatch("[0-9a-f]{64}", frame["sha256"]) is not None)


def ready_events(result: dict) -> list[str]:
    return ["accepted"] + (["engine"] if result["topology"] == "host" else []) + ["initialized", "blank"]


def admission_evidence(result: dict) -> list[str]:
    """Recompute authority from the same pre-navigation facts in both reviewers."""
    reasons = set(process_evidence(result))
    if "gpuOrderControl" in result:
        reasons.add("blank-only-gpu-order")
    if "displayBlankControl" in result:
        reasons.add("blank-only-display")
    if "hostDisplayBlankControl" in result:
        reasons.add("blank-only-host-display")
    reasons.update(refusals(result.get("startupDiagnostics")))
    reasons.update(launch_evidence.refusals(result))
    if not offline_profile.valid(result.get("offlineProfile")):
        reasons.add("invalid-offline-profile")
    if not all(offline_traffic.silent(result.get(field)) for field in ("startTraffic", "decisionTraffic")):
        reasons.add("pre-navigation-traffic-or-gap")
    base = result["baseline"]
    if (result["onlyLoopback"] is not True or base["capable"] is not False
            or not all(base.get(flag) is True for flag in ("noNewPrivileges", "uidMatches", "gidMatches"))):
        reasons.add("outer-boundary")
    if not valid_frame(result["frames"].get("blank", {}), False) or result["blankWindow"] is not True:
        reasons.add("unknown-blank")
    if result["controlLimitMs"] != CONTROL_MS or result["heartbeatLimitMs"] != HEARTBEAT_MS:
        reasons.add("wrong-limits")
    pongs = result["heartbeatMs"][:3]
    if len(pongs) != 3 or not all(milliseconds(t, HEARTBEAT_MS) for t in pongs):
        reasons.add("heartbeat-deadline")
    events = ready_events(result)
    prefix = result["timeline"][:len(events)]
    times = [row["ms"] for row in prefix]
    if (result["events"][:len(events)] != events or [row["event"] for row in prefix] != events
            or not all(milliseconds(t, CONTROL_MS) for t in times) or sorted(times) != times):
        reasons.add("startup-events")
    elif result["samples"] and result["samples"][0]["ms"] < times[-1]:
        reasons.add("sample-before-blank")
    return sorted(reasons)


def permit_fixture(result: dict) -> bool:
    try:
        return (result["phase"] == "deciding" and result["fixtureReleased"] is False
                and "failure" not in result and "lateCommand" not in result
                and result["events"] == ready_events(result)
                and len(result["timeline"]) == len(result["events"])
                and type(result["pongs"]) is int and result["pongs"] == 3
                and len(result["heartbeatMs"]) == 3 and len(result["launchCounts"]) == 3
                and not admission_evidence(result))
    except (KeyError, IndexError, TypeError, ValueError, AttributeError):
        return False


def browser_tree(rows: list[dict], controller: int) -> bool:
    """Check the whole tree, including grandchildren and adopted processes."""
    nodes = {row["pid"]: row for row in rows}
    roots = [row for row in rows if row["role"] == "browser"]
    if len(roots) != 1 or len(nodes) != len(rows) or controller in nodes:
        return False
    root = roots[0]
    for node in rows:
        if any(type(node[k]) is not int or node[k] <= 0 for k in ("pid", "start", "parent")):
            return False
        if node["role"] == "supervisor":
            continue
        seen = set()
        while node is not root:
            if node["pid"] in seen:
                return False
            seen.add(node["pid"])
            parent = nodes.get(node["parent"])
            if not parent or parent["role"] == "supervisor" or parent["start"] > node["start"]:
                return False
            node = parent
    return True


def authorized_release(result: dict) -> bool:
    """Reconcile the fixture command against evidence already available at send."""
    if admission_evidence(result):
        return False
    n = len(ready_events(result))
    timeline = result["timeline"]
    if len(timeline) <= n or result["events"][n:n + 1] != ["fixture-sent"]:
        return False
    sent = timeline[n]
    return (sent["event"] == "fixture-sent" and milliseconds(sent["ms"], CONTROL_MS)
            and sent["ms"] >= result["samples"][-1]["ms"])


def process_evidence(result: dict) -> list[str]:
    """A last good snapshot must not replace failed, stale or missing earlier samples."""
    reasons = set()
    history = result["history"]
    reasons.update(history["blockers"])
    topology = result["topology"]
    if topology not in ("direct", "host"):
        reasons.add("unknown-topology")
    if (type(history.get("additionalSockets")) is not int
            or history["additionalSockets"] != (2 if topology == "host" else 0)):
        reasons.add("second-channel")
    if len(result["samples"]) != 3 or history["snapshots"] < 3:
        reasons.add("missing-sample")
    if not consistent(result["samples"]):
        reasons.add("system-images")
    previous = None
    namespaces = {}
    last_ms = 0
    for snapshot in result["samples"]:
        reasons.update(snapshot["blockers"])
        records = snapshot["roles"]
        reasons.update(blockers(records, result["baseline"], topology))
        for row in records:
            key = row["pid"], row["start"]
            groups = (row.get("namespaceGroups"), row.get("pidDepth"), row.get("pidInit"))
            if namespaces.setdefault(key, groups) != groups:
                reasons.add("changed-namespace")
        if not browser_tree(records, result["controller"]):
            reasons.add("process-ancestry")
        if snapshot["gaps"] or len(records) != snapshot["processCount"]:
            reasons.add("incomplete-observation")
        if not milliseconds(snapshot["ms"], CONTROL_MS) or snapshot["ms"] <= last_ms:
            reasons.add("sample-time")
        last_ms = snapshot["ms"]
        current = {(r["pid"], r["start"], r["parent"], r["role"]) for r in records}
        if len({row[0] for row in current}) != len(records) or (
                previous is not None and current != previous):
            reasons.add("role-churn")
        previous = current
        owners = [r for r in records if r["role"] == ("supervisor" if topology == "host" else "browser")]
        if (len(owners) != 1 or owners[0]["parent"] != result["controller"]
                or owners[0]["pid"] != result["owner"] or not owners[0]["inheritedControl"]):
            reasons.add("owner")
        browsers = [r for r in records if r["role"] == "browser"]
        if len(browsers) != 1 or browsers[0]["pid"] != result["frames"].get("blank", {}).get("owner"):
            reasons.add("blank-owner")
        if topology == "host" and any(r["parent"] != result["owner"] for r in browsers):
            reasons.add("browser-parent")
    if previous is not None and not recorded_history(history, result["samples"][-1]["roles"], last_ms):
        reasons.add("history-mismatch")
    return sorted(reasons)


def review(result: dict) -> list[str]:
    reasons = set(admission_evidence(result))
    reasons.update(refusals(result.get("finalDiagnostics")))
    if not offline_profile.valid(result.get("endProfile")):
        reasons.add("shutdown-offline-profile")
    if not offline_traffic.silent(result.get("endTraffic")):
        reasons.add("shutdown-traffic-or-gap")
    reasons.update(launch_evidence.refusals(result, final=True))
    if result.get("failure"):
        reasons.add("control-failed")
    if result.get("lateCommand") or not milliseconds(result["controlMs"], CONTROL_MS):
        reasons.add("control-deadline")
    if result["exitCode"] != 0 or result["phase"] != "closed" or result["forcedOwnerCleanup"]:
        reasons.add("unclean-exit")
    if result["residueBeforeCleanup"] or result["residueAfterCleanup"]:
        reasons.add("residue")
    times = result["heartbeatMs"]
    if len(times) != result["pongs"] or not all(milliseconds(item, HEARTBEAT_MS) for item in times):
        reasons.add("heartbeat-deadline")
    if not result["fixtureReleased"]:
        reasons.add("fixture-withheld")
    else:
        if not authorized_release(result):
            reasons.add("unauthorized-fixture")
        if result["pongs"] != 4:
            reasons.add("missing-heartbeat")
        blank = result["frames"].get("blank", {})
        fixture = result["frames"].get("fixture", {})
        if not valid_frame(fixture, True):
            reasons.add("missing-fixture")
        elif (any(fixture[key] != blank.get(key) for key in ("owner", "xid", "x", "y"))
              or fixture["sha256"] == blank.get("sha256")):
            reasons.add("stale-window")
    expected = ready_events(result) + ["fixture-sent", "script", "pixels", "close-sent", "stopped", "exited"]
    timeline = result["timeline"]
    if result["events"] != expected or [r["event"] for r in timeline] != expected:
        reasons.add("incomplete-sequence")
    times = [r["ms"] for r in timeline]
    if not all(milliseconds(ms, CONTROL_MS) for ms in times) or sorted(times) != times:
        reasons.add("event-time")
    if times and result["controlMs"] < times[-1]:
        reasons.add("late-event")
    return sorted(reasons)


def save_frames(result: dict, state: Path, output: Path, *, prefix: str = "") -> None:
    """Copy only the observer's exact bounded file out of this private staging root."""
    from distribution import regular

    require(prefix in ("", "wayland-", "xwayland-") and result["topology"] in ("host", "direct"),
            "unexpected frame source")
    for phase, row in result["frames"].items():
        require(phase in ("blank", "fixture"), "unexpected frame")
        if not row["observed"]:
            continue
        path = state / (phase + ".png")
        require(path.resolve() == path and regular(path).st_size == row["bytes"]
                and 0 < row["bytes"] < 2*1024**2, "unexpected frame file")
        data = path.read_bytes()
        require(data[:16] == b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
                and data[16:24] == struct.pack(">II", WIDTH, HEIGHT)
                and hashlib.sha256(data).hexdigest() == row["sha256"], "frame changed")
        with (output / (prefix + result["topology"] + "-" + phase + ".png")).open("xb") as stream:
            stream.write(data)
