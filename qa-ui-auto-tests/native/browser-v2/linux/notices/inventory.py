"""Compare the exact SDK notices with the reviewed runtime, without executing CEF."""
from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import sys

from distribution import (
    CREDITS_SHA256, INDEX_SHA256, LICENSE_SHA256, NOTICES, VERSION, canonical, pinned_sdk,
    regular, require,
)
from notices.credits import extract
from signed_package import REVIEWED, reviewed_candidate


README_SHA256 = "1c09f6e3633b41566686073915ccf7d12ecfa58f55d69635d5d1bb0eb3d86422"
ORDERED_CREDITS = "4d1700e14f486d781bc4e86b5e02958bbfaec1c6e25ce7e3f1a0a2308d0539fa"
PINS = {
    "LICENSE.txt": {"bytes": 1662, "sha256": LICENSE_SHA256},
    "CREDITS.html": {"bytes": 5517269, "sha256": CREDITS_SHA256},
    "README.txt": {"bytes": 4316, "sha256": README_SHA256},
}


def read_notice(path: Path, expected: dict) -> bytes:
    size = expected["bytes"]
    require(regular(path).st_size == size, "notice length changed")
    with path.open("rb") as source:
        data = source.read(size + 1)
    require(len(data) == size and hashlib.sha256(data).hexdigest() == expected["sha256"],
            "notice content changed")
    return data


def verify_notices(sdk_root: Path, sdk_files: dict, runtime: Path, files: dict) -> dict:
    require(set(PINS) == set(NOTICES), "unreviewed notice set")
    content = {}
    for name, expected in PINS.items():
        require(sdk_files.get(name) == files.get(name) == expected, "notice inventory changed")
        original = read_notice(sdk_root / name, expected)
        content[name] = read_notice(runtime / name, expected)
        require(original == content[name], "runtime differs from SDK")
    # Parse only after every file in both trees matched the fixed raw bytes.
    credits = extract(content["CREDITS.html"])
    require(credits["entries"] == 488 and credits["titles"] == 480
            and credits["entriesSha256"] == ORDERED_CREDITS, "unreviewed Chromium credit layout")
    return credits


def audit(cache: Path) -> dict:
    cache = cache.absolute()
    sdk = pinned_sdk(cache)
    candidate = reviewed_candidate(cache)
    credits = verify_notices(cache / "sdk", sdk, candidate.runtime, candidate.files)
    return {
        "format": "linux-cef-qa-notices-v1",
        "scope": "pinned-sdk-and-qa-runtime-only",
        "cefVersion": VERSION,
        "sdkInventorySha256": INDEX_SHA256,
        "candidateInventorySha256": REVIEWED,
        "files": PINS,
        "bytes": sum(row["bytes"] for row in PINS.values()),
        "credits": credits,
        "redistributionReview": "pending",
        "codecReview": "pending",
        "updateOwner": None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    args = parser.parse_args()
    sys.stdout.buffer.write(canonical(audit(args.cache)) + b"\n")


if __name__ == "__main__":
    main()
