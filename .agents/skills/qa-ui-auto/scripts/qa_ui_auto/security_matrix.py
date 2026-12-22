"""Offline §15 index and like-for-like AC-15 sample comparison. Never launches QA."""
from __future__ import annotations

import argparse
from collections import defaultdict
from datetime import datetime
from hashlib import sha256
import json
import math
from pathlib import Path
import re
from statistics import median
import sys

PLATFORMS = ("windows", "macos", "linux")
SCENARIOS = ("first-entry", "identity-first-frame", "parallel-downloads", "private-final-close")
CONDITIONS = ("platform", "arch", "osBuild", "engineBuild", "machineClass", "buildMode",
              "probeVersion", "fixtureSha256", "workloadSha256", "scenario")
VALUES = ("elapsedMs", "rssStartBytes", "rssPeakBytes", "rssEndBytes", "remainingContexts")
FIELDS = {"sha", "runId", "trial", "finishedAt", "rawSha256", "outcome", *CONDITIONS, *VALUES}
HEX = {40: re.compile(r"[0-9a-f]{40}\Z"), 64: re.compile(r"[0-9a-f]{64}\Z")}
LABEL = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9._+-]{0,79}\Z")
ROOT = Path(__file__).resolve().parents[5]
LIMIT = 2 * 1024 * 1024
MAX_SAMPLES = 4096


def require(ok, message):
    if not ok:
        raise ValueError(message)


def string(v, pattern):
    return isinstance(v, str) and pattern.fullmatch(v) is not None


def parse_json(path):
    # A relative path in input JSON is never followed. Raw evidence stays with
    # the operator; only content identities go into this compact index.
    require(path.is_file() and not path.is_symlink(), "expected regular input file")
    with path.open("rb") as source:
        raw = source.read(LIMIT + 1)
    require(len(raw) <= LIMIT, "file too large")

    def object_without_duplicates(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, "duplicate object key")
            result[key] = value
        return result

    return json.loads(raw, object_pairs_hook=object_without_duplicates), sha256(raw).hexdigest()


def index(root):
    design = (root / "docs-feature/tao-browser-security-design.md").read_text()
    mapping, _ = parse_json(root / "docs-feature/tao-browser-security/cases.json")
    from .security_case_contracts import reviewed_contracts
    require(isinstance(mapping, dict) and set(mapping) == {f"V-{n:02}" for n in range(1, 16)},
            "expected V-01 through V-15")
    for key, ids in mapping.items():
        require(isinstance(ids, list) and bool(ids) and all(string(i, LABEL) for i in ids)
                and len(ids) == len(set(ids)), f"missing or duplicate case for {key}")
    contracts = reviewed_contracts(root / "qa-ui-auto-tests/cases", {i for ids in mapping.values() for i in ids})
    by_issue = {}
    for number, description, references in re.findall(
            r"^\| (\d{2}) \| [^|]+ \| [^|]+ \| ([^|]+) \| ([^|]+) \|$", design, re.MULTILINE):
        checks = re.findall(r"V-\d{2}", references)
        require(number not in by_issue and checks and set(checks) <= mapping.keys(), "invalid §15 row")
        by_issue[number] = {"requires": checks, "observation": description.strip(),
                            "cases": sorted({case for v in checks for case in mapping[v]}),
                            "acceptance": "not-inferred"}
    require(set(by_issue) == {f"{n:02}" for n in range(1, 50)}, "expected all 49 §15 issues")
    return {"checks": mapping, "issues": by_issue, "caseContracts": contracts}


def checked(sample, commits):
    require(isinstance(sample, dict) and set(sample) == FIELDS, "unexpected or missing sample fields")
    require(string(sample["sha"], HEX[40]) and sample["sha"] in commits, "unexpected source revision")
    for key in (*CONDITIONS, "runId"):
        require(string(sample[key], LABEL), f"invalid label: {key}")
    require(sample["platform"] in PLATFORMS and sample["scenario"] in SCENARIOS, "unknown platform/scenario")
    require(sample["buildMode"] in ("debug", "release", "qa-debug", "qa-release"), "unknown build mode")
    for key in ("fixtureSha256", "workloadSha256", "rawSha256"):
        require(string(sample[key], HEX[64]), f"invalid content identity: {key}")
    require(type(sample["trial"]) is int and 1 <= sample["trial"] <= MAX_SAMPLES, "invalid trial")
    require(isinstance(sample["finishedAt"], str) and len(sample["finishedAt"]) <= 40, "invalid time")
    stamp = datetime.fromisoformat(sample["finishedAt"].replace("Z", "+00:00"))
    require(stamp.tzinfo is not None and stamp.utcoffset() is not None, "timestamp needs timezone")
    require(sample["outcome"] in ("ok", "failed"), "unknown outcome")
    for key in VALUES:
        val = sample[key]
        optional = key == "remainingContexts" and sample["scenario"] != "private-final-close"
        if optional:
            require(val is None, "context count applies only to private-final-close")
        elif val is not None:
            require(type(val) is int and 0 <= val < 2**53, f"invalid measurement: {key}")
        else:
            require(sample["outcome"] == "failed", f"missing observed value: {key}")
    peak = sample["rssPeakBytes"]
    require(peak is None or all(x is None or x <= peak for x in (sample["rssStartBytes"], sample["rssEndBytes"])),
            "peak memory cannot be lower than a boundary sample")
    if sample["outcome"] == "ok" and sample["scenario"] == "private-final-close":
        require(sample["remainingContexts"] == 0, "live private contexts cannot be recorded as successful cleanup")
    return tuple(sample[k] for k in CONDITIONS)


def stats(values):
    ordered = sorted(values)
    return {"n": len(values), "median": median(ordered), "p95": ordered[math.ceil(.95 * len(ordered)) - 1]}


def compare(baseline, candidate, bundles):
    require(all(string(x, HEX[40]) for x in (baseline, candidate)) and baseline != candidate, "need distinct full Git SHAs")
    groups = defaultdict(dict)
    seen_runs, seen_raw, origins, count = set(), set(), [], 0
    for records, digest in bundles:
        require(isinstance(records, dict) and set(records) == {"schema", "samples"} and
                type(records["schema"]) is int and records["schema"] == 1 and isinstance(records["samples"], list), "invalid sample envelope")
        count += len(records["samples"])
        require(count <= MAX_SAMPLES, "too many samples")
        origins.append(digest)
        for s in records["samples"]:
            conditions = checked(s, (baseline, candidate))
            trial_key = s["trial"], s["sha"]
            bucket = groups[conditions]
            require(trial_key not in bucket and s["runId"] not in seen_runs and s["rawSha256"] not in seen_raw,
                    "duplicate trial, execution id or raw observation")
            bucket[trial_key] = s
            seen_runs.add(s["runId"])
            seen_raw.add(s["rawSha256"])
    cells = {p: {k: [] for k in SCENARIOS} for p in PLATFORMS}
    for conditions, bucket in sorted(groups.items()):
        info = dict(zip(CONDITIONS, conditions))
        trials = sorted({trial for trial, sha in bucket})
        missing, failures, pairs = [], [], []
        for trial in trials:
            pair = [bucket.get((trial, sha)) for sha in (baseline, candidate)]
            for label, s in zip(("baseline", "candidate"), pair):
                if s is None:
                    missing.append([trial, label])
                elif s["outcome"] != "ok":
                    failures.append([trial, label])
            if all(s and s["outcome"] == "ok" for s in pair):
                pairs.append(pair)
        metrics = {}
        for key in VALUES:
            both = [(a[key], b[key]) for a, b in pairs if a[key] is not None and b[key] is not None]
            if both:
                metrics[key] = {"baseline": stats([a for a, b in both]), "candidate": stats([b for a, b in both]),
                                "pairedDelta": stats([b-a for a, b in both])}
        cells[info["platform"]][info["scenario"]].append({
            "conditions": info, "unpaired": missing, "failures": failures, "pairedSuccessful": len(pairs),
            "samples": [bucket[key] for key in sorted(bucket)], "metrics": metrics})
    complete = all(groups and all(not g["unpaired"] and not g["failures"] for g in groups)
                   for platform in cells.values() for groups in platform.values())
    return {"baseline": baseline, "candidate": candidate, "inputFileSha256": origins, "cells": cells,
            "sampleCoverage": "paired-all-cells" if complete else "incomplete",
            "releaseAcceptance": "not-assessed"}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--baseline", required=True)
    p.add_argument("--candidate", required=True)
    p.add_argument("--samples", type=Path, action="append", default=[])
    p.add_argument("--require-pairs", action="store_true", help="require all performance cells, not release acceptance")
    args = p.parse_args()
    try:
        result = compare(args.baseline, args.candidate, [parse_json(f) for f in args.samples])
        result["traceability"] = index(ROOT)
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 2 if args.require_pairs and result["sampleCoverage"] != "paired-all-cells" else 0
    except (OSError, ValueError, TypeError, KeyError) as exc:
        print(f"Invalid security review input: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
