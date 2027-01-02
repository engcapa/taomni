"""Project only typed, bounded, comparison-host Windows admission receipts."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

from .package import check, read

STAGES = frozenset("""
entry inventory copy copy-integrity container ownership profile route spawn bootstrap
wfp-engine wfp-rules wfp-commit intent verify-boundary job gpu-intent child-image
child-command network-token gpu-token child-token required-children sockets
gpu-modules gpu-warp gpu-swiftshader gpu-missing-d3d11
""".split())
FIELDS = {"schema", "stage", "diagnostic", "admitted", "elapsedMs", "childMask", "line", "win32", "wfp", "timeout"}
UUID_RECEIPT = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.json")


def project(raw):
    row = json.loads(raw)
    check(isinstance(row, dict) and set(row) == FIELDS
          and type(row["stage"]) is str and row["stage"] in STAGES
          and all(type(row[k]) is bool for k in ("diagnostic", "admitted", "timeout"))
          and all(type(row[k]) is int for k in ("schema", "elapsedMs", "childMask", "line", "wfp"))
          and row["schema"] == 1 and 0 <= row["elapsedMs"] <= 86_400_000
          and 0 <= row["childMask"] <= 63 and 0 <= row["line"] < 2**32 and 0 <= row["wfp"] < 2**32
          and (row["win32"] is None or type(row["win32"]) is int and -(2**31) <= row["win32"] < 2**31)
          and (not row["admitted"] or not row["timeout"] and row["win32"] is None),
          "Invalid Windows admission evidence")
    return row


def collect(home: Path):
    base = home / "data/.qa-browser-metrics"
    if not os.path.lexists(base):
        return []
    check(base.is_dir() and base.resolve(strict=True) == base, "Unowned Windows admission evidence")
    files = sorted(base.iterdir())
    check(len(files) <= 256, "Excessive Windows admission evidence")
    records = []
    for path in files:
        # Live writers atomically publish named .json files from NamedTempFile.
        if re.fullmatch(r"\.tmp[A-Za-z0-9]{6}", path.name):
            continue
        check(UUID_RECEIPT.fullmatch(path.name), "Unrecognized Windows admission evidence")
        records.append(project(read(path, 1024)))
    return records
