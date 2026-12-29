"""Reconcile offline Linux evidence with the live checks before reporting success."""
from __future__ import annotations

import hashlib
import math
from pathlib import Path
import struct

from control_clock import CONTROL_MS, HEARTBEAT_MS
from sandbox_observer import blockers, require
from x11_surface import HEIGHT, WIDTH


def milliseconds(value, limit):
    return type(value) in (float, int) and math.isfinite(value) and 0 <= value < limit


def process_evidence(result: dict) -> list[str]:
    """A last good snapshot must not replace failed, stale or missing earlier samples."""
    reasons = set()
    history = result["history"]
    reasons.update(history["blockers"])
    topology = result["topology"]
    if topology not in ("direct", "host"):
        reasons.add("unknown-topology")
    if topology == "host" and history["additionalSockets"] != 3:
        reasons.add("second-channel")
    if len(result["samples"]) != 3 or history["snapshots"] < 3:
        reasons.add("missing-sample")
    previous = None
    last_ms = 0
    for snapshot in result["samples"]:
        reasons.update(snapshot["blockers"])
        records = snapshot["roles"]
        reasons.update(blockers(records, result["baseline"], topology))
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
    if previous is not None and {(pid, start) for pid, start, _, _ in previous} != {
            (r["pid"], r["start"]) for r in history["processes"]}:
        reasons.add("history-mismatch")
    return sorted(reasons)


def review(result: dict) -> list[str]:
    reasons = set(process_evidence(result))
    if not result["onlyLoopback"] or result["baseline"]["capable"] or not result["baseline"]["noNewPrivileges"]:
        reasons.add("outer-boundary")
    if result.get("failure"):
        reasons.add("control-failed")
    if result.get("lateCommand") or not milliseconds(result["controlMs"], CONTROL_MS):
        reasons.add("control-deadline")
    if result["controlLimitMs"] != CONTROL_MS or result["heartbeatLimitMs"] != HEARTBEAT_MS:
        reasons.add("wrong-limits")
    if result["exitCode"] != 0 or result["phase"] != "closed" or result["forcedOwnerCleanup"]:
        reasons.add("unclean-exit")
    if result["residueBeforeCleanup"] or result["residueAfterCleanup"]:
        reasons.add("residue")
    times = result["heartbeatMs"]
    if len(times) != result["pongs"] or not all(milliseconds(item, HEARTBEAT_MS) for item in times):
        reasons.add("heartbeat-deadline")
    if not result["blankWindow"] or result["frames"].get("blank", {}).get("marker") is not False:
        reasons.add("unknown-blank")
    if not result["fixtureReleased"]:
        reasons.add("fixture-withheld")
    else:
        if result["pongs"] != 4:
            reasons.add("missing-heartbeat")
        if result["frames"].get("fixture", {}).get("marker") is not True:
            reasons.add("missing-fixture")
    expected = ["accepted"] + (["engine"] if result["topology"] == "host" else [])
    expected += ["initialized", "blank", "fixture-sent", "script", "pixels", "close-sent", "stopped", "exited"]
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
