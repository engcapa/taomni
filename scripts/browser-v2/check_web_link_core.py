"""Map every TC-BROWSER-009 contract item and review separate Core evidence.

Run with --full for the original and current step + checkpoint ledger. Supply
--run <Windows report folder> for a supplemental, offline case review. Nothing
here launches a runner or treats a Core observation as a signed Browser pass.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys

from check_legacy_qa import BASE, CASES, ROOT, decode, digest, require
from web_link_retention import compare_link_case

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / ".agents/skills/qa-ui-auto/scripts"))
from qa_ui_auto.provenance import input_digest

FROZEN = "28218f75e96323fb756141363bd5e6f1ca810a260a67ccda19d1ad6be078a0e5"
ONLINE = "TC-BROWSER-009"
CORE = "TC-BV2-LINK-MARKDOWN-001"


def read_manifest() -> dict:
    plan = json.loads((HERE / "web_link_core.json").read_bytes())
    require(digest(plan) == FROZEN, "unexpected change to the 009 freeze or online replay scope")
    retained = json.loads((HERE / "web_link_retention.json").read_bytes())
    require(digest(retained) == plan["enhanced"]["retention_sha256"],
            "unexpected change to the DEC-09 replacement ledger")
    return plan


def load_case(case_id: str) -> tuple[Path, dict]:
    files = list((ROOT / CASES).glob(f"{case_id}-*.testcase.yaml"))
    require(len(files) == 1, f"{case_id}: expected one case")
    document = decode(files[0].read_bytes())
    require(document["id"] == case_id, f"{case_id}: unexpected id")
    return files[0], document


def verify_selection(policy: dict, dependencies: dict) -> None:
    for key in (ONLINE, CORE):
        require(policy["cases"].count(key) == 1, f"{key}: missing or duplicate selection")
        require(dependencies.get(key) == [], f"{key}: unexpected dependency gate")
        require(key not in policy["unavailable"] and key not in policy["requires_plugin"]
                and not any(key in row.get("cases", {}) for row in policy["opt_in"].values()),
                f"{key}: hidden behind an exclusion or prerequisite")


def verify_shape(document: dict, frozen: dict) -> None:
    label = frozen.get("id", "original")
    require(len(document["steps"]) == frozen["steps"], f"{label}: changed step count")
    requirements = document["verification"]["requirements"]
    counts = [len(row["checkpoints"]) for row in requirements]
    require(counts == frozen["checkpoints"], f"{label}: changed checkpoint counts")


def verify_content(path: Path, frozen: dict) -> None:
    require(input_digest(path) == frozen["sha256"], f"{frozen['id']}: changed case content")


def requirements_by_step(document: dict) -> dict:
    references = {}
    for req in document["verification"]["requirements"]:
        for index in req["actions"]:
            references.setdefault(index, []).append({"requirement": req["id"], "role": "action"})
        for check in req["checkpoints"]:
            references.setdefault(check["step"], []).append({
                "requirement": req["id"], "role": "checkpoint",
                "expectation_sha256": digest(check["expectation"]),
            })
    return references


def overlap(plan: dict, core: dict) -> dict:
    """Ranges point to related actions and never replace any enhanced step."""
    related, start = {}, 1
    references = requirements_by_step(core)
    for section in plan["ranges"]:
        left, right = section["enhanced"]
        require(left == start and right >= left, f"unmapped or repeated online step {start}")
        evidence = None
        if section["core"] is not None:
            first, last = section["core"]
            require(1 <= first <= last <= len(core["steps"]), "out-of-range Core evidence")
            matches = [ref for index in range(first, last + 1) for ref in references.get(index, [])]
            checkpoints = sorted({item["requirement"] for item in matches if item["role"] == "checkpoint"})
            require(bool(checkpoints), f"Core range {first}-{last} lacks an observable result")
            evidence = {"steps": [first, last], "requirements": checkpoints}
        for i in range(left, right + 1):
            related[i] = {"core_context": evidence, "replay": section["purpose"]}
        start = right + 1
    require(len(related) == plan["enhanced"]["steps"], "incomplete online replay inventory")
    return related


def ledger(plan: dict, original: dict, enhanced: dict, core: dict) -> dict:
    for stage, case in (("original", original), ("enhanced", enhanced), ("core", core)):
        verify_shape(case, plan[stage])
    require(digest(original) == plan["original"]["semantic_sha256"], "unexpected original contract")
    history = compare_link_case(original, enhanced, digest, require)
    previous = {item["current"]: item for item in history["steps"]}
    require(len(previous) == len(original["steps"]), "missing original mapping")
    inserted = set(history["added_steps"])
    related = overlap(plan, core)
    references = requirements_by_step(enhanced)
    rows = []
    for i, step in enumerate(enhanced["steps"], 1):
        require((i in inserted) != (i in previous), f"ambiguous lineage at step {i}")
        rows.append({
            "enhanced": i, "verb": next(iter(step)), "sha256": digest(step),
            "original": previous.get(i, {}).get("original"),
            "change": previous.get(i, {}).get("change", "added"),
            "references": references.get(i, []), **related[i],
        })
    return {
        "original_commit": BASE, "enhanced_commit": plan["enhanced"]["commit"],
        "original_steps": len(previous), "added_steps": len(inserted),
        "original_checkpoints": sum(plan["original"]["checkpoints"]),
        "enhanced_checkpoints": sum(plan["enhanced"]["checkpoints"]),
        "enhanced_steps": len(rows), "core_steps": len(core["steps"]),
        "core_checkpoints": sum(plan["core"]["checkpoints"]),
        "open_gates": plan["gates"],
        "mapping": {
            "original_to_enhanced": history, "enhanced_replay": rows,
            "core_additions": plan["core"]["additions"], "companions": plan["companions"],
        },
    }


def check() -> tuple[dict, dict, dict]:
    plan = read_manifest()
    require(BASE == plan["original"]["commit"], "unexpected legacy baseline")
    ci = ROOT / "qa-ui-auto-tests/ci"
    verify_selection(decode((ci / "policy.yaml").read_bytes()),
                     decode((ci / "dependencies.yaml").read_bytes()))
    for case_id, keys in plan["companions"].items():
        _, neighbor = load_case(case_id)
        found = [item["id"] for item in neighbor["verification"]["requirements"]]
        require(all(found.count(key) == 1 for key in keys), f"{case_id}: missing adjacent coverage")
    documents = {}
    for stage in ("enhanced", "core"):
        frozen = plan[stage]
        path, document = load_case(frozen["id"])
        require(path == ROOT / frozen["file"], f"{stage}: changed case path")
        verify_content(path, frozen)
        documents[stage] = document
    original = decode(subprocess.check_output(
        ["git", "show", f"{BASE}:{plan['enhanced']['file']}"], cwd=ROOT,
    ))
    report = ledger(plan, original, documents["enhanced"], documents["core"])
    return report, plan["core"], documents["core"]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="include every mapped step")
    parser.add_argument("--run", type=Path, action="append", default=[],
                        help="supplementary review of a Windows run folder, once per mode")
    args = parser.parse_args()
    report, frozen, core = check()
    if not args.full:
        report.pop("mapping")
    report["scope"] = "Static retention only. All signed online gates remain open."
    if args.run:
        from web_link_core_evidence import review
        from qa_ui_auto.provenance import execution_identity
        identity = execution_identity(ROOT)
        evidence = [review(path, frozen, core, identity) for path in args.run]
        require(len({row["mode"] for row in evidence}) == len(evidence), "duplicate report mode")
        report["supplemental_core_review"] = evidence
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.CalledProcessError) as error:
        # Do not echo arbitrary report fields, paths or fixture URLs.
        reason = str(error) if type(error) is ValueError else type(error).__name__
        raise SystemExit(f"009 review failed: {reason}") from None
