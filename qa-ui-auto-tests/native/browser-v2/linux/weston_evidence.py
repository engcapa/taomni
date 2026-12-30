"""Correlate compositor buffers with the three independent Linux role samples.

This optional observation concerns a mapped buffer. It cannot establish the
final desktop composition or grant permission to load the fixed document.
"""
from __future__ import annotations

import hashlib
import re

from distribution import require

from weston_pixels import SIZE, check_differences

WHITE = hashlib.sha256(b"\xff" * SIZE).hexdigest()
SHAPE = {"roots": 1, "main": 1, "width": 800, "height": 500,
         "bufferWidth": 800, "bufferHeight": 500, "outputs": 1}
OWNER = ("pid", "local", "start", "object")
INTEGER_FIELDS = set(SHAPE) | set(OWNER) | {"seq"}


def assess(report: dict) -> bool:
    observation = report["weston"]
    rows = observation["frames"]
    if (observation["error"] is not None or report["fixtureReleased"] is not False
            or "blank" not in report["events"] or len(report["samples"]) != 3 or len(rows) < 3):
        return False
    first = rows[0]
    if not (first["pid"] > 1 and first["local"] > 1 and first["object"] > 0 and first["start"] > 0):
        return False
    for index, row in enumerate(rows):
        if (row["seq"] != first["seq"] + index or row["sha256"] != WHITE
                or any(row[k] != v for k, v in SHAPE.items())
                or any(row[k] != first[k] for k in OWNER)):
            return False
    for sample in report["samples"]:
        owners = [r for r in sample["roles"] if r["role"] == "browser"]
        if len(owners) != 1:
            return False
        owner = owners[0]
        if (owner["imageKnown"] is not True or owner["mappedExpectedCef"] is not True
                or (owner["pid"], owner["start"]) != (first["local"], first["start"])):
            return False
    return True


def is_digest(value) -> bool:
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def check_observation(report: dict) -> None:
    require(report["backend"] == report["display"]["backend"] == "wayland"
            and report["fixtureReleased"] is False and not report.get("frames")
            and not report.get("blankWindow")
            and all("wayland-surface-unverified" in s["blockers"] for s in report["samples"]),
            "observation cannot authorize Wayland content")
    meta = report["weston"]
    compositor = report["display"]["peers"]["weston"]
    require(set(meta) == {"version", "tool", "compositorPid", "compositorStart", "error", "frames",
                          "consistentBlank"}
            and type(meta["version"]) is int and meta["version"] == 2
            and type(meta["compositorPid"]) is int and meta["compositorPid"] == compositor["pid"] > 1
            and type(meta["compositorStart"]) is int and meta["compositorStart"] == compositor["start"] > 0
            and meta["error"] in (None, "lost", "rejected", "overflow")
            and isinstance(meta["frames"], list) and len(meta["frames"]) <= 256,
            "invalid observer identity")
    require(set(meta["tool"]) == {"header", "module", "client"}
            and all(is_digest(v) for v in meta["tool"].values()), "invalid observer inputs")
    for row in meta["frames"]:
        require(set(row) == INTEGER_FIELDS | {"sha256", "difference"}
                and all(type(row[k]) is int and row[k] >= 0 for k in INTEGER_FIELDS)
                and (row["sha256"] is None or is_digest(row["sha256"])),
                "invalid buffer record")
        check_differences(row, WHITE)
    require(meta["consistentBlank"] is assess(report), "inconsistent compositor observation")
