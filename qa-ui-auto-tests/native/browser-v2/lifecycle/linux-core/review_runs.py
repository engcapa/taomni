"""Reconcile a local Core Linux selection with actual Browser and Native attempts.

This reader never executes a case or infers hosted, signing or release approval.
A retry cannot hide an earlier failure or fill in another execution mode.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "scripts/browser-v2"))
from check_linux_legacy_runs import (  # noqa: E402
    CASES, MIB, check_checkout, checked_file, decode, digest_file, execution_identity,
    input_digest, read, record, require, verify_files, verify_run,
)

MODES = ("browser", "native")


def identifiers(values: list) -> set[str]:
    require(type(values) is list and values and all(
        type(key) is str and re.fullmatch(r"TC-[a-zA-Z0-9-]{1,128}", key) for key in values
    ) and len(set(values)) == len(values), "missing, repeated or invalid case ID")
    return set(values)


def selection(plan: dict, head: str, identity: dict) -> dict[str, dict]:
    """Require a complete local Linux selection, including every selected shard."""
    require(plan["schema"] == "qa-ui-auto.ci-selection.v1"
            and plan["head"] == head and plan["identity"] == identity
            and plan["scope"] == "selected" and plan["native_release"] is True
            and plan["gaps"] == [] and plan["unreviewed"] == [],
            "expected a reviewed Linux release plan for this exact checkout")
    groups = {group["id"]: identifiers(group["selected_ids"]) for group in plan["groups"]}
    require(len(groups) == len(plan["groups"]) == 2
            and set(groups) == {"linux-browser", "linux-native"}
            and set(plan["reasons"]) == set.union(*groups.values()), "incomplete group selection")
    builds = plan["builds"]
    require(len(builds) == 1 and builds[0]["platform"] == "Linux" and builds[0]["profile"] == "release"
            and type(builds[0]["id"]) is str and builds[0]["id"], "missing Linux release build")
    expected = {}
    for mode in MODES:
        group = "linux-" + mode
        entries = [e for e in plan["entries"] if e["mode"] == mode]
        selected = {}
        indices = set()
        for entry in entries:
            index = entry["shard_index"]
            require(entry["platform"] == "Linux" and entry["platform_key"] == "linux"
                    and entry["group_id"] == group
                    and entry["build_id"] == (builds[0]["id"] if mode == "native" else "")
                    and type(index) is int and index not in indices
                    and type(entry["shard_count"]) is int and entry["shard_count"] == len(entries),
                    "inconsistent shard or native build")
            indices.add(index)
            ids = identifiers(entry["selected_ids"])
            require(type(entry["case_digests"]) is dict and set(entry["case_digests"]) == ids
                    and not ids.intersection(selected), "missing or duplicate shard input")
            selected.update(entry["case_digests"])
        require(indices == set(range(len(entries))) and set(selected) == groups[group],
                "missing shard or case")
        expected[mode] = selected
    require(all(e["mode"] in MODES for e in plan["entries"]), "unexpected execution mode")
    return expected


def catalog(checkout: Path, expected: dict) -> dict:
    """Bind each planned pair to the exact YAML and declared modes at this HEAD."""
    wanted = set(expected["browser"]) | set(expected["native"])
    found = {}
    folder = checkout / CASES
    for path in folder.glob("TC-*.testcase.yaml"):
        stem = path.name.removesuffix(".testcase.yaml")
        if not any(stem == key or stem.startswith(key + "-") for key in wanted):
            continue
        case = decode(read(path, 4 * MIB))
        key = case["id"]
        if key not in wanted:
            continue
        require(key not in found and (stem == key or stem.startswith(key + "-")), "ambiguous case")
        sha = input_digest(path)
        for mode in MODES:
            enabled = mode in case["modes"] and (mode != "native" or "Linux" in case.get("native_platforms", ["Linux"]))
            require(enabled == (key in expected[mode]), f"{key}: plan and declared modes differ")
            if enabled:
                require(expected[mode][key] == sha, f"{key}: different YAML digest")
        found[key] = (case, sha)
    require(set(found) == wanted, "missing planned YAML")
    return found


def coverage(expected: dict, runs: list[dict]) -> dict:
    attempts = defaultdict(list)
    seen = set()
    for run in runs:
        require(run["run"] not in seen, "duplicate execution")
        seen.add(run["run"])
        mode = run["mode"]
        for case in run["cases"]:
            key = case["id"]
            require(mode in expected and key in expected[mode]
                    and case["caseSha256"] == expected[mode][key], "unplanned attempt")
            attempts[mode, key].append(case["status"])
    modes = {}
    for mode, planned in expected.items():
        groups = {name: [] for name in ("passed", "failed", "skipped", "mixed", "unobserved")}
        outcomes = Counter()
        for key in sorted(planned):
            statuses = attempts[mode, key]
            outcomes.update(statuses)
            if not statuses:
                groups["unobserved"].append(key)
            elif len(set(statuses)) > 1:
                groups["mixed"].append(key)
            else:
                groups[statuses[0]].append(key)
        modes[mode] = dict(planned=len(planned), attempts=dict(outcomes), **groups)
    return modes


def review(checkout: Path, head: str, plan_file: Path, pin: str, folders: list[Path],
           native_checkout: Path | None = None, binary_sha256: str | None = None) -> dict:
    native = native_checkout or checkout
    roots = {checkout, native}
    for root in roots:
        check_checkout(root, head)
    raw = read(plan_file, 8 * MIB)
    require(hashlib.sha256(raw).hexdigest() == pin, "selection digest differs")
    identity = execution_identity(checkout)
    require(native == checkout or execution_identity(native) == identity, "different native inputs")
    expected = selection(record(raw), head, identity)
    cases = catalog(checkout, expected)
    runs = []
    binary = None
    require(folders, "need at least one local execution")
    for folder in folders:
        require(any(folder.is_relative_to(root / "qa-ui-auto-report") for root in roots),
                "report outside the selected checkouts")
        summary, receipt, count = verify_files(folder)
        is_native = summary["mode"] == "native"
        require(folder.is_relative_to((native if is_native else checkout) / "qa-ui-auto-report"),
                "report from the wrong checkout")
        if is_native and binary is None:
            path = native / "src-tauri/target/qa-ui-auto/release/taomni"
            require(path.is_file() and path.resolve() == path and binary_sha256
                    and digest_file(path) == binary_sha256, "expected the original pinned QA Release")
            binary = binary_sha256
        row = verify_run(folder, summary, receipt, identity, cases, binary)
        runs.append(dict(row, artifacts=count))
    modes = coverage(expected, runs)
    for root in roots:
        check_checkout(root, head)
    return dict(scope="local-linux-selected-inputs", checkout=head, identity=identity, selectionSha256=pin,
                binarySha256=binary, modes=modes, runs=runs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--checkout", required=True, type=Path)
    parser.add_argument("--head", required=True)
    parser.add_argument("--plan", required=True, type=Path)
    parser.add_argument("--plan-sha256", required=True)
    parser.add_argument("--native-checkout", type=Path)
    parser.add_argument("--binary-sha256")
    parser.add_argument("runs", nargs="+", type=Path)
    args = parser.parse_args()
    try:
        result = review(args.checkout.resolve(strict=True), args.head, args.plan.absolute(), args.plan_sha256,
                        [path.absolute() for path in args.runs],
                        args.native_checkout.resolve(strict=True) if args.native_checkout else None,
                        args.binary_sha256)
    except (ValueError, TypeError, AttributeError, KeyError, IndexError, OSError, subprocess.CalledProcessError):
        parser.error("invalid plan, checkout or run evidence")
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0 if all(len(m["passed"]) == m["planned"] for m in result["modes"].values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
