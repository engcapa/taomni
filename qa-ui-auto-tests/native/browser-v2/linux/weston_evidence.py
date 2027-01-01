"""Correlate compositor buffers with the three independent Linux role samples.

Compare each mapped buffer with its rectangle on the private software
desktop. These post-run facts never grant permission to load the document.
"""
from __future__ import annotations

import re

import weston_live
from distribution import require
from weston_pixels import check_differences

WHITE = weston_live.WHITE
SHAPE = {"roots": 1, "main": 1, "width": 800, "height": 500,
         "bufferWidth": 800, "bufferHeight": 500, "outputs": 1}
OWNER = ("pid", "local", "start", "object")
INTEGER_FIELDS = set(SHAPE) | set(OWNER) | {"seq", "monotonicNs"}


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


def matching_output(rows: list[dict], reference: str) -> bool:
    if len(rows) < 3:
        return False
    first = rows[0]["output"]
    for index, row in enumerate(rows):
        output = row["output"]
        if (row["seq"] != rows[0]["seq"] + index or row["sha256"] != reference
                or output["status"] != 0 or output["sha256"] != reference
                or row["difference"] != output["difference"]
                or any(output[k] != first[k] for k in ("window", "x", "y"))):
            return False
    return True


def settled_from(rows: list[dict], reference: str) -> int:
    """Bound the startup fade in calibration only. Never discard a later mismatch."""
    require(all(r["output"]["status"] == 0 for r in rows), "missing calibration frame")
    for index, row in enumerate(rows):
        if row["output"]["sha256"] == reference:
            require(matching_output(rows[index:], reference), "unstable calibration output")
            return index
    raise ValueError("unverified calibration output")


def output_blank(report: dict) -> bool:
    return assess(report) and matching_output(report["weston"]["frames"], WHITE)


def check_output(row: dict) -> None:
    output = row["output"]
    fields = {"status", "window", "x", "y"}
    require(isinstance(output, dict) and set(output) == fields | {"sha256", "difference"}
            and all(type(output[k]) is int and output[k] >= 0 for k in fields)
            and output["status"] <= 6, "invalid output record")
    if output["status"] == 0:
        require(0 < output["window"] < 2**32 and output["x"] <= 640 and output["y"] <= 400
                and is_digest(output["sha256"]) and is_digest(row["sha256"])
                and all(row[k] == v for k, v in SHAPE.items()), "unbound output pixels")
    else:
        require(output["sha256"] is None and output["window"] == output["x"] == output["y"] == 0,
                "spurious output pixels")
    check_differences(output, WHITE)


def check_live(report: dict) -> None:
    """Replay the exact prefix delivered before shutdown, including earlier mismatches."""
    proof = report.get("seatProof")
    if proof == {"state": "unverified"}:
        return
    keys = {"originNs", "checkedNs", "frames", "fresh", "last"}
    require(isinstance(proof, dict) and proof.keys() == keys | {"state", "sha256"}
            and proof["state"] == "observed" and is_digest(proof["sha256"])
            and all(type(proof[k]) is int and 0 < proof[k] < 2**64 for k in keys),
            "invalid seat proof")
    timeline = report["timeline"]
    blank, = [entry for entry in timeline if entry["event"] == "blank"]
    duration = (proof["checkedNs"] - proof["originNs"]) / 1_000_000
    require(len(report["samples"]) == 3
            and 0 <= blank["ms"] <= report["samples"][0]["ms"] <= report["samples"][-1]["ms"]
            <= duration <= report["controlMs"] <= report["controlLimitMs"]
            and all(entry["ms"] >= duration for entry in timeline[timeline.index(blank) + 1:]),
            "late seat evidence")
    opened = proof["originNs"] + round(blank["ms"] * 1_000_000)
    rows = report["weston"]["frames"][:proof["frames"]]
    require(len({row["pid"] for row in rows}) == 1, "changed global seat owner")
    expected = weston_live.prove([weston_live.packet(row) for row in rows],
                                 weston_live.owner(report), opened, proof["checkedNs"])
    require(all(proof[k] == v for k, v in expected.items()), "unbound live observation")


def check_observation(report: dict) -> None:
    require(report["backend"] == report["display"]["backend"] == "wayland"
            and report["fixtureReleased"] is False and not report.get("frames")
            and not report.get("blankWindow")
            and all("wayland-surface-unverified" in s["blockers"] for s in report["samples"]),
            "observation cannot authorize Wayland content")
    meta = report["weston"]
    compositor = report["display"]["peers"]["weston"]
    require(set(meta) == {"version", "tool", "compositorPid", "compositorStart", "error", "frames",
                          "consistentBlank", "outputBlank", "readySeq"}
            and type(meta["version"]) is int and meta["version"] == 4
            and type(meta["readySeq"]) is int and 3 <= meta["readySeq"] <= 600
            and type(meta["compositorPid"]) is int and meta["compositorPid"] == compositor["pid"] > 1
            and type(meta["compositorStart"]) is int and meta["compositorStart"] == compositor["start"] > 0
            and meta["error"] in (None, "lost", "rejected", "overflow")
            and isinstance(meta["frames"], list) and len(meta["frames"]) <= weston_live.MAX_FRAMES,
            "invalid observer identity")
    require(set(meta["tool"]) == {"header", "module", "client"}
            and all(is_digest(v) for v in meta["tool"].values()), "invalid observer inputs")
    previous = 0
    for row in meta["frames"]:
        require(set(row) == INTEGER_FIELDS | {"sha256", "difference", "output"}
                and all(type(row[k]) is int and row[k] >= 0 for k in INTEGER_FIELDS)
                and meta["readySeq"] < row["seq"] <= 1850
                and previous < row["monotonicNs"] < 2**64
                and (row["sha256"] is None or is_digest(row["sha256"])),
                "invalid buffer record")
        check_differences(row, WHITE)
        check_output(row)
        previous = row["monotonicNs"]
    check_live(report)
    require(meta["outputBlank"] is output_blank(report), "inconsistent desktop observation")
    require(meta["consistentBlank"] is assess(report), "inconsistent compositor observation")
