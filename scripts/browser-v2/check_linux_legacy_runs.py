"""Reconcile local Linux Browser and Native attempts with one exact V2 checkout.

Use one invocation per checkout. Never convert skipped or older executions
to candidate passes. The output contains no step arguments or failure text.
"""
from __future__ import annotations

import argparse
from collections import Counter
from datetime import datetime
import json
import math
from pathlib import Path
import re
import subprocess
import sys

from check_legacy_qa import CASES, GLOB, ROOT, decode, digest, require
sys.path.insert(0, str(ROOT / ".agents/skills/qa-ui-auto/scripts"))
from qa_ui_auto.behavior_contract import execution_contract
from qa_ui_auto.provenance import digest_file, execution_identity, input_digest
from web_link_core_evidence import MIB, artifact, file_index, read


def record(raw: bytes) -> dict:
    def unique(pairs):
        data = dict(pairs)
        require(len(data) == len(pairs), "duplicate report field")
        return data

    data = json.loads(raw, object_pairs_hook=unique)
    require(type(data) is dict, "expected a report object")
    return data


def checked_file(root: Path, name: str) -> Path:
    path = root / name
    require(name and "\\" not in name and path.is_relative_to(root)
            and path.relative_to(root).as_posix() == name and ".." not in path.parts
            and path.resolve(strict=True) == path and path.is_file()
            and path.stat().st_nlink == 1, "expected a unique regular file in this run")
    return path


def verify_files(root: Path) -> tuple[dict, dict, int]:
    require(root.resolve(strict=True) == root and re.fullmatch(r"run-\d{8}-\d{6}-\d+", root.name),
            "an original run directory is required")
    receipt = record(read(checked_file(root, "runner_receipt.json"), 8 * MIB))
    require(receipt["receiptId"] == "receipt-" + root.name, "receipt for a different run")
    index = file_index(receipt)
    for row in index.values():
        path = checked_file(root, row["path"])
        require(type(row["bytes"]) is int and row["bytes"] == path.stat().st_size
                and row["sha256"] == "sha256:" + digest_file(path), "artifact mismatch")
    require(any(a["path"] == "summary.json" for a in index.values()), "summary not recorded")
    summary = record(artifact(root, index, "summary.json", 64 * MIB))
    return summary, receipt, len(index)


def elapsed(value) -> bool:
    return type(value) in (float, int) and math.isfinite(value) and value >= 0


def attempt(result: dict, case: dict, sha: str, mode: str) -> dict:
    key = case["id"]
    status = result["status"]
    timings = result.get("step_timings", [])
    steps = case["steps"]
    require(result["case_sha256"] == sha and key == result["id"]
            and mode in case["modes"] and (mode != "native" or "Linux" in case.get("native_platforms", ["Linux"]))
            and result["step_count"] == len(steps) and elapsed(result["duration_sec"]),
            f"{key}: different case or execution mode")
    require(status in ("passed", "failed", "skipped") and len(timings) <= len(steps),
            f"{key}: invalid outcome")
    for n, row in enumerate(timings, 1):
        terminal = status == "failed" and n == len(timings)
        require(type(row["index"]) is int and row["index"] == n and elapsed(row["duration_sec"])
                and row["verb"] == next(iter(steps[n - 1]))
                and row["status"] == ("failed" if terminal else "passed"), f"{key}: step {n} mismatch")
    expected = execution_contract(case["verification"], result, dry_run=False)
    require(digest(expected) == digest(result["verification"]), f"{key}: inconsistent checkpoints")
    failure = result["failure"]
    skipped = result["fixtures_skipped"] or result.get("skipped_reason")
    entry = dict(id=key, status=status, caseSha256=sha, steps=len(steps), observed=len(timings))
    if status == "passed":
        require(failure is None and not skipped and len(timings) == len(steps)
                and expected["requirements"] and expected["review"] == "reviewed"
                and all(item["status"] == "passed" for item in expected["requirements"]),
                f"{key}: incomplete passing case")
    elif status == "failed":
        require(failure and not skipped and timings and failure["step_index"] == len(timings)
                and failure["verb"] == timings[-1]["verb"], f"{key}: conflicting failure")
        entry.update(failedStep=len(timings), failedAction=timings[-1]["verb"])
    else:
        require(skipped and failure is None and not timings, f"{key}: unexplained skip")
        entry["skipSha256"] = digest(skipped)
    return entry


def report_delay(summary: dict, receipt: dict) -> float:
    # The runner takes these readings separately: after execution, then
    # after writing reports. The receipt binds the earlier summary bytes.
    require(receipt["startedAt"] == summary["started_at"], "different start times")
    times = (receipt["startedAt"], summary["finished_at"], receipt["finishedAt"])
    start, finished, sealed = (datetime.fromisoformat(value) for value in times)
    require(all(t.tzinfo is not None for t in (start, finished, sealed))
            and start <= finished <= sealed, "impossible report timeline")
    return (sealed - finished).total_seconds()


def verify_run(root: Path, summary: dict, receipt: dict, identity: dict, catalog: dict, binary: str | None) -> dict:
    mode = summary["mode"]
    require(summary["schema"] == "qa-ui-auto.summary.v1" and mode in ("browser", "native")
            and summary["platform"] == "Linux" and summary["dry_run"] is False
            and summary["identity_stable"] is True and summary["identity"] == identity,
            "different or unstable execution identity")
    require(receipt["purpose"] == f"{mode}-runner" and receipt["exitCode"] == summary["exit_code"]
            and re.fullmatch("[a-f0-9]{64}", summary["conditions_sha256"]), "execution mismatch")
    if mode == "native":
        app = summary["native_identity"]
        require(app["identifier"] == "com.taomni.app.qa" and app["profile"] == "release"
                and app["source_sha256"] == identity["source_sha256"]
                and binary and app["binary_sha256"] == binary, "wrong native release")
    ids = [row["id"] for row in summary["cases"]]
    selected = summary["selection"]
    require(ids and len(ids) == len(set(ids)) and not selected["not_selected"]
            and sorted(ids) == sorted(selected["requested"]) == sorted(selected["selected"]),
            "partial, empty or duplicate selection")
    results = []
    for row in summary["cases"]:
        require(row["id"] in catalog, "unexpected case")
        case, sha = catalog[row["id"]]
        results.append(attempt(row, case, sha, mode))
    totals = Counter(item["status"] for item in results)
    counts = {name: totals[name] for name in ("passed", "failed", "skipped")}
    require(summary["totals"] == dict(total=len(ids), **counts)
            and type(summary["exit_code"]) is int and summary["exit_code"] in ({1} if totals["failed"] else {0, 1} if totals["skipped"] else {0}),
            "wrong totals or exit")
    return dict(run=root.name, mode=mode, conditionsSha256=summary["conditions_sha256"], cases=results,
                counts=counts, reportDelaySec=report_delay(summary, receipt), receiptIdentity=digest(receipt))


def check_checkout(checkout: Path, head: str):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=checkout, text=True).strip()

    require(re.fullmatch("[0-9a-f]{40}", head) and git("rev-parse", "HEAD") == head
            and not git("status", "--porcelain", "--untracked-files=normal"),
            "expected a clean, pinned checkout")


def review(checkout: Path, head: str, folders: list[Path]) -> dict:
    check_checkout(checkout, head)
    identity = execution_identity(checkout)
    catalog = {}
    for file in (checkout / CASES).glob(GLOB):
        case = decode(file.read_bytes())
        key = case["id"]
        require(re.fullmatch("TC-BROWSER-[0-9]{3}", key) and key not in catalog
                and file.name.startswith(key + "-"), "ambiguous legacy case")
        catalog[key] = (case, input_digest(file))
    require(len(catalog) == 70, "legacy inventory changed")
    seen, runs = set(), []
    binary = None
    for root in folders:
        require(root.name not in seen and root.is_relative_to(checkout / "qa-ui-auto-report"),
                "duplicate or foreign report")
        seen.add(root.name)
        summary, receipt, count = verify_files(root)
        if summary["mode"] == "native" and binary is None:
            path = checkout / "src-tauri/target/qa-ui-auto/release/taomni"
            require(path.is_file() and path.resolve() == path, "missing native release")
            binary = digest_file(path)
        row = verify_run(root, summary, receipt, identity, catalog, binary)
        runs.append(dict(row, artifacts=count))
    require(runs, "at least one execution is required")
    modes = {}
    for mode in ("browser", "native"):
        results = [case for run in runs if run["mode"] == mode for case in run["cases"]]
        eligible = {key for key, (case, _) in catalog.items() if mode in case["modes"]
                    and (mode != "native" or "Linux" in case.get("native_platforms", ["Linux"]))}
        attempted = {item["id"] for item in results}
        modes[mode] = dict(eligible=len(eligible), unique=len(attempted),
                           attempts=Counter(item["status"] for item in results),
                           unobserved=sorted(eligible - attempted))
    check_checkout(checkout, head)
    return dict(scope="local-linux-legacy-only", commit=head, identity=identity, binarySha256=binary,
                modes=modes, runs=runs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--checkout", required=True, type=Path)
    parser.add_argument("--head", required=True)
    parser.add_argument("runs", nargs="+", type=Path)
    args = parser.parse_args()
    try:
        data = review(args.checkout.resolve(strict=True), args.head, [path.absolute() for path in args.runs])
    except (ValueError, TypeError, AttributeError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error) if type(error) is ValueError else "invalid checkout or incomplete evidence")
    print(json.dumps(data, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
