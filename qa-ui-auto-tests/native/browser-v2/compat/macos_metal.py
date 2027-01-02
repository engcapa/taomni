"""Independent macOS Metal control. Never select a CEF backend or waive a case."""
from __future__ import annotations

import json
from pathlib import Path
import re
import subprocess
import tempfile

from runtime import current, require, vendor
import mac_graphics

TARGET = {"darwin-x86_64": "macosx64", "darwin-aarch64": "macosarm64"}


def measure(folder, sdk):
    raw = {}
    unavailable = False
    try:
        mac_graphics.preflight(folder, sdk, raw)
    except mac_graphics.AngleUnavailable:
        unavailable = True
    row = raw["metal"]
    # The existing probe needs the model floor and a nonzero device registry
    # ID internally. Neither a model, an identifier nor raw output is evidence
    # for publication. Recompute ANGLE blockers before projecting fixed fields.
    require(all(type(row[k]) is int and row[k] >= 0 for k in
                ("exitCode", "deviceCount", "registryId", "redPixels", "whitePixels"))
            and type(row["mac2"]) is bool and type(row["readbackPassed"]) is bool
            and re.fullmatch("[a-zA-Z]+[0-9]+,[0-9]+", row["model"])
            and re.fullmatch("[a-f0-9]{64}", row["binarySha256"]), "Invalid macOS control")
    reasons = mac_graphics.blockers(row)
    require(row["blockers"] == reasons and bool(reasons) == unavailable
            and "metal-readback" not in reasons, "Inconsistent ANGLE evidence")
    # Both 800 x 500 frames must complete on a real command queue and match
    # byte for byte. This measures only the control, never a CEF Helper.
    return dict(status="unavailable" if unavailable else "eligible", reasons=reasons,
                binarySha256=row["binarySha256"], mac2=row["mac2"],
                queueReadback=row["readbackPassed"], redPixels=row["redPixels"],
                whitePixels=row["whitePixels"])


def capture(scratch: Path, output: Path, record: dict) -> bool:
    platform = current()
    require(platform in TARGET and platform == record["platform"]
            and re.fullmatch("[a-f0-9]{40}", record["source"])
            and re.fullmatch("[a-f0-9]{64}", record["current"]["sha256"]),
            "Unbound macOS comparison")
    proof = dict(schema=1, source=record["source"], platform=platform, cef=vendor.VERSION,
                 packageSha256=record["current"]["sha256"], scope="independent-metal-control")
    try:
        with tempfile.TemporaryDirectory(dir=scratch, prefix="metal-") as work:
            proof.update(measure(Path(work), TARGET[platform]))
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError) as error:
        # Keep the normal signed campaign running even when a compiler,
        # signature check, allocation or readback fails. Never call it a skip.
        if isinstance(error, subprocess.TimeoutExpired):
            stage = "timeout"
        elif isinstance(error, (OSError, subprocess.SubprocessError)):
            stage = "tool"
        else:
            stage = "validation"
        proof.update(status="invalid", reasons=[stage])
    with (output / "macos-metal.json").open("x", encoding="ascii") as stream:
        json.dump(proof, stream, sort_keys=True, indent=2, allow_nan=False)
    return proof["status"] != "invalid"
