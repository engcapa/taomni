"""Bound the position and extent of differences in a white Weston control.

Summaries explain a failed comparison. Only the original full-buffer hash,
identity, shape and sequence checks can establish exact agreement.
"""
from __future__ import annotations

from distribution import require


WIDTH, HEIGHT = 800, 500
SIZE = WIDTH * HEIGHT * 4
INSET = 16


def differences(data: bytes) -> dict:
    """Count changed bytes and a half-open pixel rectangle. Retain no pixel values."""
    require(len(data) == SIZE, "unexpected control dimensions")
    total = SIZE - data.count(255)
    if not total:
        return {"changed": 0, "fourth": 0, "inner": 0, "bounds": None}
    left, top, right, bottom = WIDTH, HEIGHT, 0, 0
    inner = 0
    stride = WIDTH * 4
    for y in range(HEIGHT):
        row = data[y * stride:(y + 1) * stride]
        tail = row.lstrip(b"\xff")
        if not tail:
            continue
        left = min(left, (stride - len(tail)) // 4)
        right = max(right, (len(row.rstrip(b"\xff")) + 3) // 4)
        top = min(top, y)
        bottom = y + 1
        if INSET <= y < HEIGHT - INSET:
            inside = row[INSET * 4:-INSET * 4]
            inner += len(inside) - inside.count(255)
    return {"changed": total, "fourth": WIDTH * HEIGHT - data[3::4].count(255),
            "inner": inner, "bounds": [left, top, right, bottom]}


def check_differences(row: dict, white: str):
    summary = row["difference"]
    if row["sha256"] is None:
        require(summary is None, "unexpected evidence without a frame")
        return
    counts = ("changed", "fourth", "inner")
    require(isinstance(summary, dict) and set(summary) == {*counts, "bounds"}
            and all(type(summary[k]) is int for k in counts), "invalid pixel counters")
    total, fourth, inner = (summary[k] for k in counts)
    bounds = summary["bounds"]
    require((row["sha256"] == white) == (total == 0), "pixel digest mismatch")
    if total == 0:
        require(bounds is None and fourth == inner == 0, "unexpected change in a white control")
        return
    require(isinstance(bounds, list) and len(bounds) == 4 and all(type(n) is int for n in bounds),
            "invalid change bounds")
    left, top, right, bottom = bounds
    require(0 <= left < right <= WIDTH and 0 <= top < bottom <= HEIGHT, "out-of-frame change")
    area = (right - left) * (bottom - top)
    cols = max(0, min(WIDTH - INSET, right) - max(INSET, left))
    rows = max(0, min(HEIGHT - INSET, bottom) - max(INSET, top))
    inside = cols * rows
    require(0 < total <= 4 * area and 0 <= fourth <= area and 0 <= total - fourth <= 3 * area
            and 0 <= inner <= 4 * inside and 0 <= total - inner <= 4 * (area - inside),
            "change counters disagree with dimensions")
