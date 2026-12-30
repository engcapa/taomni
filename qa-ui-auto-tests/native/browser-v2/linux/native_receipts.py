"""Read signed Linux prototype evidence for two Native QA cases.

The input selects run directories by name and independently recorded receipt
digests. No file, program, URL or command named by a case is executed.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import sys

import fault_records
import mount_controls
import receipt_replay as receipts
import review_replacement
import storage_controls
from distribution import require
from runtime_image import CLIENT, HOST
from signed_package import REVIEWED, ROOT

PACKAGE = "TC-BV2-010"
ENGINE = "TC-BV2-011"
RUNS = {PACKAGE: ("matrix", "replacement", "faults"), ENGINE: ("matrix", "desktop")}
EVIDENCE = ROOT / "qa-ui-auto-report/_local"


def selection(case: str, pins: str) -> dict:
    """Require independent desktop and ordinary launch receipts for the engine."""
    require(case in RUNS and 0 < len(pins) <= 512, "unexpected Linux case or input")
    result = {}
    for item in pins.split(","):
        match = re.fullmatch(r"(matrix|replacement|faults|desktop)=(cef-[a-z0-9-]{1,60})@([a-f0-9]{64})", item)
        require(match is not None and match[1] not in result, "invalid or repeated receipt")
        result[match[1]] = (match[2], match[3])
    require(set(RUNS[case]) <= result.keys()
            and len({name for name, _ in result.values()}) == len(result)
            and len({pin for _, pin in result.values()}) == len(result), "incomplete or reused receipts")
    return {kind: result[kind] for kind in RUNS[case]}


def read_receipt(directory: Path, pin: str) -> dict:
    return receipts.parse(receipts.Archive(directory).read("receipt.json", pin))


def verify_owner(row: dict, layout: str) -> None:
    """Require a real installed client mapping even for a refused launch."""
    require(row["onlyLoopback"] is True and row["topology"] == layout
            and len(row["samples"]) == 3, "missing offline runtime observation")
    owners = {}
    for sample in row["samples"]:
        for role, image in (("browser", CLIENT), ("supervisor", HOST)):
            items = [r for r in sample["roles"] if r["role"] == role]
            if role == "supervisor" and layout == "direct":
                require(not items, "unexpected direct host")
                continue
            require(len(items) == 1, "unverified mapping owner")
            item = items[0]
            identity = (item["pid"], item["start"], item["parent"])
            images = item["runtimeImages"]
            require(all(type(n) is int and n > 0 for n in identity)
                    and owners.setdefault(role, identity) == identity
                    and item["imageKnown"] is True and item["mappedExpectedCef"] is True
                    and type(images) is list and image in images
                    and (("libcef.so" in images) if role == "browser" else images == [HOST]),
                    "unexpected installed image or owner")
    primary = owners["supervisor" if layout == "host" else "browser"]
    require(primary[0] == row["owner"] and primary[2] == row["controller"]
            and (layout == "direct" or owners["browser"][2] == primary[0]), "unrelated entry")


def verify_displays(folder: Path, data: dict) -> list[str]:
    # Full replay has verified every callback, digest, role and refusal.
    # Require actual mounted library observations independently for TASK-02A.
    archive = receipts.Archive(folder)
    verified = []
    for item in data["controls"]:
        raw = receipts.parse(archive.read(item["topology"] + ".json", item["receipt"]))
        try:
            verify_owner(raw, item["topology"])
        except ValueError:
            # An early failure can leave fewer than three samples. Retain
            # reconciliation for diagnosis but never pass either case.
            continue
        verified.append(item["topology"])
    return sorted(verified)


def assess_engine(matrix: dict) -> dict:
    expected = {prefix + layout for prefix in ("", "xwayland-", "wayland-") for layout in receipts.LAYOUTS}
    controls = matrix["controls"]
    require(controls.keys() == expected and all(type(v) is list for v in controls.values())
            and type(matrix["failedDisruptions"]) is list, "missing launch controls")
    counts = {name: len(values) for name, values in controls.items()}
    return {"blockedControls": counts, "failedDisruptions": len(matrix["failedDisruptions"]),
            "passed": not any(counts.values()) and not matrix["failedDisruptions"]}


def desktop_summary(report: dict, native: dict) -> dict:
    """Count blank-only lifetimes separately. No ordinary launch credit."""
    labels = {mode + "-" + action for mode in ("host-display-blank", "display-blank")
              for action in ("close", "kill", "recover", "recover-again")}
    expected = 8 if report["displayOnly"] else 12
    counts = report["guardedObservations"]
    tracked = report["tracked"]
    require(report["launches"] == expected and report["reopened"] == 2
            and len(tracked) == expected and all(type(n) is int and 4 <= n <= 128 for n in tracked)
            and counts.keys() == labels and report["fixtureReleased"] is False
            and report["sandboxGatePassed"] is False, "missing desktop recovery evidence")
    for row in counts.values():
        require(row.keys() == {"gpu-process", "network"}
                and all(type(n) is int and 0 <= n <= 3 for n in row.values()),
                "inconsistent guardian counts")
    return {"binarySha256": native["binary_sha256"], "sourceSha256": native["source_sha256"],
            "launches": expected, "reopened": 2, "tracked": tracked,
            "guardedObservations": counts, "socketHints": report["serviceObservations"],
            "guardsComplete": all(n == 3 for row in counts.values() for n in row.values()),
            "fixtureReleased": False}


def desktop_replay(directory: Path, pin: str) -> dict:
    # The owner is a fixed sibling in the checkout. An evidence directory
    # must never be on the module search path.
    owner = Path(__file__).resolve().parent.parent / "owner"
    require(owner.resolve() == owner and (owner / "review_owner.py").is_file(), "missing owner reviewer")
    saved = sys.path[:]
    try:
        sys.path.insert(0, str(owner))
        import review_owner
        require(Path(review_owner.__file__).resolve() == owner / "review_owner.py", "wrong owner reviewer")
        return review_owner.review(directory, pin)
    finally:
        sys.path[:] = saved


def replay(case: str, pins: str) -> dict:
    inputs = selection(case, pins)
    sources = {}
    key_ids = set()
    installers = set()
    results = {}
    for kind, (name, pin) in inputs.items():
        directory = EVIDENCE / name
        data = read_receipt(directory, pin)
        checker = {"matrix": receipts.reconcile, "faults": fault_records.replay,
                   "replacement": review_replacement.replay, "desktop": desktop_replay}[kind]
        results[kind] = checker(directory, pin)
        if kind == "matrix":
            mappings = verify_displays(directory, data)
        if kind == "desktop":
            desktop = desktop_summary(results[kind], data["desktop"]["qaDesktop"])
        key = data["qaPublicKeySha256"]
        require(re.fullmatch(r"[0-9a-f]{64}", key) and key not in key_ids, "invalid or reused QA signer")
        key_ids.add(key)
        installers.add(data["installer"]["sha256"])
        sources[kind] = data["sources"]
    require(len(installers) == 1 and all(src == sources["matrix"] for src in sources.values()),
            "mixed installer or source identity")
    proof = {"case": case, "inventory": REVIEWED, "installer": installers.pop(),
             "receipts": {key: digest for key, (_, digest) in inputs.items()},
             "sourceInputs": len(sources["matrix"]), "offlineMappings": mappings,
             "scriptSha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
             "sandboxGatePassed": False}
    mapped = mappings == ["direct", "host"]
    if case == ENGINE:
        engine = assess_engine(results["matrix"])
        return {**proof, **engine, "desktop": desktop,
                "passed": mapped and engine["passed"] and desktop["guardsComplete"]}
    # Run the two real filesystem controls now. Neither touches the installed
    # application or the supplied evidence. Missing private mounts must fail.
    return {**proof, "replacement": results["replacement"], "faults": results["faults"],
            "storage": storage_controls.run(), "mounts": mount_controls.run(), "passed": mapped}


if __name__ == "__main__":
    require(sys.platform == "linux" and os.getuid() != 0 and len(sys.argv) == 2, "Linux QA only")
    print(json.dumps(replay(sys.argv[1], sys.stdin.read(513)), sort_keys=True))
