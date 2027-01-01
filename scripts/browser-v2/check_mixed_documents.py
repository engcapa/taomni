"""Verify 002/004/011/017 retention alongside the independent Core workflows.

--full prints every original, inserted and reused step plus all checkpoint
digests. No static result is execution evidence for the Core or signed module.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import json
from pathlib import Path
import subprocess
import sys

from check_legacy_qa import BASE, CASES, PASSIVE_FRAME, ROOT, decode, digest, require
from document_retention import compare_documents

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / ".agents/skills/qa-ui-auto/scripts"))
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.provenance import input_digest
from qa_ui_auto.testcase import validate_doc

FROZEN = "01b779d2cb3410934f4a6ece211d07c67dbc5ec259940b44d1989b27b6ed6d92"
LEGACY = tuple(f"TC-BROWSER-{name}" for name in ("002", "004", "011", "017"))
CLOSE = "TC-BV2-OFFLINE-CLOSE-001"
RETURN = "TC-BV2-OFFLINE-RETURN-001"
TARGETS = (CLOSE, RETURN)


def manifest() -> dict:
    plan = json.loads((HERE / "mixed_document_core.json").read_bytes())
    require(digest(plan) == FROZEN and plan["original"] == BASE, "changed mixed-workflow freeze")
    data = json.loads((HERE / "document_retention.json").read_bytes())
    # 008 and the independent policy cases have separate, evolving reviews.
    require(digest({key: data[key] for key in LEGACY}) == plan["document_ledger_sha256"],
            "changed original document ledger")
    return plan


def select(policy: dict, dependencies: dict) -> None:
    for name in (*LEGACY, *TARGETS):
        require(policy["cases"].count(name) == 1, f"{name}: missing or duplicate CI selection")
        require(name not in policy["unavailable"] and name not in policy["requires_plugin"]
                and not any(name in row.get("cases", {}) for row in policy["opt_in"].values())
                and dependencies.get(name) == [], f"{name}: unexpected dependency gate")


def load(name: str, frozen: dict | None = None) -> dict:
    found = list((ROOT / CASES).glob(f"{name}-*.testcase.yaml"))
    require(len(found) == 1, f"{name}: expected one case")
    path = found[0]
    if frozen is not None:
        require(path == ROOT / frozen["file"] and input_digest(path) == frozen["sha256"],
                f"{name}: changed case path or contents")
    case = decode(path.read_bytes())
    require(case["id"] == name, f"{name}: unexpected case id")
    if frozen is not None:
        verify_size(case, frozen)
    if name in TARGETS:
        require(not validate_doc(case, source=name) and not validate_contract(case, require_review=True),
                f"{name}: invalid executable contract")
    return case


def verify_size(case: dict, metadata: dict, prefix: str = "") -> None:
    counts = [len(row["checkpoints"]) for row in case["verification"]["requirements"]]
    require(len(case["steps"]) == metadata[prefix + "steps"] and counts == metadata[prefix + "checkpoints"],
            f"{case['id']}: changed step or checkpoint counts")


def phases_for(metadata: dict) -> dict:
    phases = {}
    for phase in metadata["phases"]:
        first, last = phase["range"]
        require(first == len(phases) + 1 and last >= first, "overlap or gap in the replay scope")
        require(phase["scope"] and phase["owner"] in {"setup", "online", "core", "neighbor", "mixed"},
                "unknown or unexplained replay scope")
        for i in range(first, last + 1):
            phases[i] = phase
    require(len(phases) == metadata["steps"], "incomplete replay scope")
    return phases


def points(case: dict) -> dict:
    by_step = defaultdict(list)
    for row in case["verification"]["requirements"]:
        for point in row["checkpoints"]:
            require(point["step"] in row["results"], "checkpoint missing from results")
            by_step[point["step"]].append({
                "id": row["id"], "expectation_sha256": digest(point["expectation"]),
            })
    return by_step


def direct_steps(source: dict, target: dict, metadata: dict, phases: dict) -> dict:
    """A repeated verb alone does not establish reuse. Compare the complete action."""
    name = source["id"]
    require(metadata["target"] == target["id"], f"{name}: incorrect Core target")
    start, current = source["steps"], target["steps"]
    before, after = points(source), points(target)
    mapped = defaultdict(list)
    seen = set()
    for first, last, destination in metadata["runs"]:
        require(1 <= first <= last <= len(start) and 1 <= destination
                and destination + last - first <= len(current), f"{name}: invalid step interval")
        for i in range(first, last + 1):
            j = destination + i - first
            require(j not in seen and phases[i]["owner"] in {"core", "mixed", "setup"},
                    f"{name}: duplicate destination or online substitution at {i}")
            seen.add(j)
            require(digest(start[i - 1]) == digest(current[j - 1]), f"{name}: changed action {i} -> {j}")
            require(not before.get(i) or after.get(j), f"{name}: no Core checkpoint at {j}")
            mapped[i].append({"step": j, "checkpoints": after.get(j, [])})
    missing = [i for i, phase in phases.items() if phase["owner"] == "core" and i not in mapped]
    require(not missing, f"{name}: missing Core steps {missing}")
    return mapped


def map_case(original: dict, source: dict, target: dict, meta: dict) -> dict:
    verify_size(original, meta, "original_")
    verify_size(source, meta)
    require(digest(original) == meta["original_sha256"], "unexpected original document case")
    history = compare_documents(original, source, digest, require, PASSIVE_FRAME)
    old = {r["current"]: r for r in history["steps"]}
    inserted = set(history["added_steps"])
    refs = points(source)
    phases = phases_for(meta)
    direct = direct_steps(source, target, meta, phases)
    rows = []
    for index, action in enumerate(source["steps"], 1):
        require((index in old) != (index in inserted), "ambiguous or missing original action")
        rows.append({
            "enhanced": index, "original": old.get(index, {}).get("original"),
            "change": old.get(index, {}).get("change", "inserted"),
            "verb": next(iter(action)), "sha256": digest(action), "checkpoints": refs.get(index, []),
            "phase_start": phases[index]["range"][0], "owner": phases[index]["owner"],
            "core": direct.get(index, []),
        })
    return {
        "case": source["id"], "target": target["id"],
        "original_steps": len(old), "original_checkpoints": sum(meta["original_checkpoints"]),
        "enhanced_steps": len(rows), "enhanced_checkpoints": sum(meta["checkpoints"]),
        "core_steps": sum(row["owner"] == "core" for row in rows),
        "core_checkpoints": sum(len(row["checkpoints"]) for row in rows if row["owner"] == "core"),
        "detail": {"history": history, "phases": meta["phases"], "enhanced": rows},
    }


def check() -> tuple[dict, dict]:
    plan = manifest()
    directory = ROOT / "qa-ui-auto-tests/ci"
    select(decode((directory / "policy.yaml").read_bytes()),
           decode((directory / "dependencies.yaml").read_bytes()))
    for name, keys in plan["neighbor"].items():
        neighbor = load(name)
        found = [r["id"] for r in neighbor["verification"]["requirements"]]
        require("native" in neighbor["modes"] and all(found.count(key) == 1 for key in keys),
                f"{name}: single-file cancellation or explicit reopen is missing")
    cases = {name: load(name, info) for name, info in plan["cases"].items()}
    reports = []
    for name in LEGACY:
        meta = plan["cases"][name]
        original = decode(subprocess.check_output(["git", "show", f"{BASE}:{meta['file']}"], cwd=ROOT))
        reports.append(map_case(original, cases[name], cases[meta["target"]], meta))
    totals = {key: sum(row[key] for row in reports) for key in (
        "original_steps", "original_checkpoints", "enhanced_steps", "enhanced_checkpoints",
        "core_steps", "core_checkpoints",
    )}
    return {
        "scope": "Static action and checkpoint mapping only. Every original online and mixed replay remains open.",
        "original_commit": BASE, "enhanced_commit": plan["enhanced"],
        "neighbor": plan["neighbor"], "totals": totals, "retained": reports,
        "independent": {key: plan["cases"][key] for key in TARGETS},
    }, cases


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="include each action and checkpoint")
    parser.add_argument("--tab-dir", type=Path, action="append", default=[],
                        help="optional offline diagnostic for a new case's tab observations folder")
    args = parser.parse_args()
    report, cases = check()
    if args.tab_dir:
        from mixed_document_trace import analyze, read_trace
        report["diagnostics"] = []
        for folder in args.tab_dir:
            require(folder.name in TARGETS, "provide a dedicated Core case folder")
            report["diagnostics"].append(analyze(cases[folder.name], read_trace(folder)))
    if not args.full:
        for item in report["retained"]:
            item.pop("detail")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
