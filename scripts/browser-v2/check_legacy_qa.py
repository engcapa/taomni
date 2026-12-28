"""Compare Browser V2's retained QA steps and requirements with the frozen base.

Run from a checkout with the original git objects and the qa-ui-auto Python
dependencies. This static comparison never starts a test or infers a pass.
"""
from __future__ import annotations

import argparse
from copy import deepcopy
import hashlib
from io import BytesIO
import json
from pathlib import Path
import subprocess
import tarfile

import yaml


BASE = "be592bd48b9ac424d44b39ad0b4d41ca26e7854e"
ROOT = Path(__file__).resolve().parents[2]
CASES = Path("qa-ui-auto-tests/cases")
GLOB = "TC-BROWSER-*.testcase.yaml"

# These are exact reviewed changes, not exemptions for the whole case.
# 008 step 14 retains the negative script/event/link predicate and adds
# default-src, form-action, base-uri, no-referrer and absent src checks.
PASSIVE_FRAME = (
    "9aa0475740a94cf33d06b50a8ddbb9af3c06cc680af4b2cf4567322902a53c43",
    "f30c356e295050255d84b5cd3d31d6f24c7ac6f937dcc4aaf905fdda4fc3d56c",
)
# 049 added 19-22 after wrong-password rejection and 37-49 after relaunch.
# These steps and R2 cover the original archive, journal and bookmark.
RESTORE_ADDITIONS = "92824dd200ca6dfbb05c24fec113a91188e401cc1ccbe4e5d5d5aa81f5b7d887"


def digest(value: object) -> str:
    payload = json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(payload).hexdigest()


def require(ok: bool, message: str) -> None:
    if not ok:
        raise ValueError(message)


def decode(raw: bytes) -> dict:
    return yaml.load(raw, Loader=getattr(yaml, "CSafeLoader", yaml.SafeLoader))


def frozen() -> dict[str, dict]:
    content = subprocess.check_output(
        ["git", "archive", "--format=tar", BASE, (CASES / GLOB).as_posix()], cwd=ROOT,
    )
    with tarfile.open(fileobj=BytesIO(content)) as archive:
        return {entry.name: decode(archive.extractfile(entry).read())
                for entry in archive if entry.isfile()}


def remap(requirement: dict, step_map: dict[int, int]) -> dict:
    result = deepcopy(requirement)
    for field in ("actions", "results"):
        result[field] = [step_map[value] for value in requirement[field]]
    for checkpoint in result["checkpoints"]:
        checkpoint["step"] = step_map[checkpoint["step"]]
    return result


def compare(original: dict, candidate: dict) -> dict:
    case_id = original["id"]
    for field in set(original) | set(candidate):
        if field not in {"steps", "verification", "description"}:
            require(original.get(field) == candidate.get(field), f"{case_id}: changed {field}")
    previous = original["verification"]
    current = candidate["verification"]
    for field in set(previous) | set(current):
        if field != "requirements":
            require(previous.get(field) == current.get(field), f"{case_id}: changed {field}")

    steps = original["steps"]
    actual = candidate["steps"]
    requirements = current["requirements"]
    step_map = {step: step for step in range(1, len(steps) + 1)}
    additions = []
    if case_id == "TC-BROWSER-049":
        require(len(steps) == 32 and len(actual) == 49 and len(requirements) == 2,
                f"{case_id}: unexpected restore coverage")
        require(digest([actual[18:22], actual[36:], requirements[1]]) == RESTORE_ADDITIONS,
                f"{case_id}: changed cleanup or bookmark checks")
        step_map.update({step: step + 4 for step in range(19, 33)})
        additions = [*range(19, 23), *range(37, 50)]
        requirements = requirements[:1]

    require(len(actual) == len(steps) + len(additions), f"{case_id}: unexpected step count")
    details = []
    for old, new in step_map.items():
        before, after = digest(steps[old - 1]), digest(actual[new - 1])
        strengthened = case_id == "TC-BROWSER-008" and old == 14
        valid = (before, after) == PASSIVE_FRAME if strengthened else before == after
        require(valid, f"{case_id}: unreviewed step {old} -> {new}")
        details.append({
            "original": old, "current": new, "verb": next(iter(steps[old - 1])),
            "change": "strengthened" if strengthened else "preserved",
            "original_sha256": before, "current_sha256": after,
        })

    require(len(requirements) == len(previous["requirements"]), f"{case_id}: requirements changed")
    checks = []
    for old, new in zip(previous["requirements"], requirements, strict=True):
        require(digest(remap(old, step_map)) == digest(new),
                f"{case_id}: unreviewed requirement {old['id']}")
        checks.append({
            "id": old["id"],
            "checkpoints": [
                {"original": c["step"], "current": step_map[c["step"]],
                 "expectation_sha256": digest(c["expectation"])}
                for c in old["checkpoints"]
            ],
        })
    return {"id": case_id, "steps": details, "requirements": checks, "added_steps": additions}


def counts(cases: dict[str, dict]) -> dict:
    requirements = [r for c in cases.values() for r in c["verification"]["requirements"]]
    return {
        "cases": len(cases),
        "steps": sum(len(c["steps"]) for c in cases.values()),
        "requirements": len(requirements),
        "checkpoints": sum(len(r["checkpoints"]) for r in requirements),
    }


def audit(full: bool = False) -> dict:
    baseline = frozen()
    current = {p.relative_to(ROOT).as_posix(): decode(p.read_bytes())
               for p in (ROOT / CASES).glob(GLOB)}
    require(len(baseline) == 70 and baseline.keys() == current.keys(),
            "legacy case files changed, review every added, removed or renamed ID")
    ids = {case["id"] for case in baseline.values()}
    require(len(ids) == 70, "duplicate frozen ID")
    mappings = [compare(baseline[name], current[name]) for name in sorted(baseline)]
    report = {
        "scope": "static-only", "baseline_commit": BASE,
        "original": counts(baseline), "current": counts(current),
        "identical_steps": sum(step["change"] == "preserved" for c in mappings for step in c["steps"]),
        "strengthened_steps": sum(step["change"] == "strengthened" for c in mappings for step in c["steps"]),
    }
    if full:
        report["mappings"] = mappings
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="Include per-step and checkpoint mapping")
    args = parser.parse_args()
    print(json.dumps(audit(args.full), indent=2, sort_keys=True))
