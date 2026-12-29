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

from document_retention import CASES as DOCUMENT_CASES, compare_documents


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


# The approved Mail decision moves consent from Browser identities to the
# current Core profile. Pin both versions of each complete row (check,
# method and reason) in order. The file-substitution check in 053 is unchanged.
MAIL_FILE_SUBSTITUTION = "e10ae4bc08049cdc64424a98910c5570d1ec2c75d74b47f10f953256d85ac81c"
MAIL_NATIVE_REVIEWS = {
    "TC-BROWSER-053": (
        ("7a0c97339649c83f493f59db2688c17cfd526bd1162d546d9f0301ab475d24e6",
         "56968994c232efe943fffcb747fc7ff892964cadf9ff037d34940fd90a50ee57"),
        (MAIL_FILE_SUBSTITUTION, MAIL_FILE_SUBSTITUTION),
    ),
    "TC-BROWSER-054": (
        ("dceb2638ffa693bcb445920799be433065d829b9278077be5b6269cfef58e577",
         "fb730f97a01f1167d9dd45ed8f092cbc126ffcc574753c3c49d4feb714d9231e"),
    ),
}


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


def compare_mail_reviews(case_id: str, previous: dict, current: dict) -> list[dict]:
    expected = MAIL_NATIVE_REVIEWS[case_id]
    before, after = previous.get("native"), current.get("native")
    require(isinstance(before, list) and isinstance(after, list)
            and len(before) == len(after) == len(expected), f"{case_id}: changed native review count")
    rows = []
    for number, (old, new, pair) in enumerate(zip(before, after, expected, strict=True), 1):
        a, b = digest(old), digest(new)
        require((a, b) == pair, f"{case_id}: unreviewed native item {number}")
        rows.append({
            "original": number, "current": number,
            "change": "preserved" if a == b else "core-profile",
            "original_sha256": a, "current_sha256": b,
        })
    return rows


# Design §3.2 step 5 retires the managed remote browser. Pin both sides of
# the replacement including the old manual persistence review. The original
# ID, peer, platforms, setup, authentication, result handoff and error checks
# remain mandatory. See legacy-qa-retention.md for the per-checkpoint mapping.
REMOTE_REPLACEMENTS = {
    12: ("4d3e66ef628df88f50027ba6197aea814c82a7a359c0ccc172e9488844ea1074",
         "f0b365b4e9df17d1aacc675a12e711b287174c7d1e1daa6e56013eb33866371d"),
    13: ("362a350fa0ae968b634e3314e68142752779489cad39613d43b5394de09c95a6",
         "180229dece495e48052c69a2f2b769feb92d7c4c5794a67bef6aa5dff87a78d8"),
}
REMOTE_REVIEW = (
    "5a4f3f2f0a27f357273513ac05124c38ce79d4e96c4c241add9093b43d950c65",
    "7d910e6db196fb336d76246a60168af95c5841bed5502d13e026089b9322631f",
)
REMOTE_ADDITIONS = "4a9f12ff5123988f4c7dce5b57e50bf18fb8b2ede26e4276a785e3c36819136c"


def compare_retired_browser(original: dict, candidate: dict) -> dict:
    key = "TC-BROWSER-033"
    for field in set(original) | set(candidate):
        if field not in {"steps", "title", "description", "verification"}:
            require(original.get(field) == candidate.get(field), f"{key}: changed {field}")
    review = tuple(digest([item["title"], item.get("description"), item["verification"]])
                   for item in (original, candidate))
    require(review == REMOTE_REVIEW, f"{key}: unreviewed retirement requirements or boundary")
    steps, actual = original["steps"], candidate["steps"]
    require(len(steps) == 15 and len(actual) == 18 and digest(actual[15:]) == REMOTE_ADDITIONS,
            f"{key}: changed refusal, screen or no-contact checks")
    details = []
    for number, step in enumerate(steps, 1):
        before, after = digest(step), digest(actual[number - 1])
        replacement = REMOTE_REPLACEMENTS.get(number)
        require((before, after) == replacement if replacement else before == after,
                f"{key}: unreviewed step {number}")
        details.append({
            "original": number, "current": number, "verb": next(iter(step)),
            "change": "retired-and-replaced" if replacement else "preserved",
            "original_sha256": before, "current_sha256": after,
        })
    old = original["verification"]["requirements"][0]
    now = candidate["verification"]["requirements"][0]
    assertions = {check["step"]: check["expectation"] for check in now["checkpoints"]}
    mapped = []
    for check in old["checkpoints"]:
        step = check["step"]
        mapped.append({
            "original": step, "current": step,
            "expectation_sha256": digest(check["expectation"]),
            "current_expectation_sha256": digest(assertions[step]),
            "also_verified_by": [16, 17] if step in (6, 13, 14) else [],
        })
    return {"id": key, "steps": details, "requirements": [{"id": old["id"], "checkpoints": mapped}],
            "added_steps": [16, 17, 18]}


def compare(original: dict, candidate: dict) -> dict:
    case_id = original["id"]
    if case_id in DOCUMENT_CASES:
        return compare_documents(original, candidate, digest, require, PASSIVE_FRAME)
    if case_id == "TC-BROWSER-033":
        return compare_retired_browser(original, candidate)
    if case_id == "TC-BROWSER-009":
        from web_link_retention import compare_link_case
        return compare_link_case(original, candidate, digest, require)
    if case_id == "TC-BROWSER-063":
        from settings_retention import compare_settings_case
        return compare_settings_case(original, candidate, digest, require, remap)
    for field in set(original) | set(candidate):
        if field not in {"steps", "verification", "description"}:
            require(original.get(field) == candidate.get(field), f"{case_id}: changed {field}")
    previous = original["verification"]
    current = candidate["verification"]
    mail_reviews = None
    if case_id in MAIL_NATIVE_REVIEWS:
        mail_reviews = compare_mail_reviews(case_id, previous, current)
    for field in set(previous) | set(current):
        if field == "native" and mail_reviews is not None:
            continue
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
        require(before == after, f"{case_id}: unreviewed step {old} -> {new}")
        details.append({
            "original": old, "current": new, "verb": next(iter(steps[old - 1])),
            "change": "preserved",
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
    result = {"id": case_id, "steps": details, "requirements": checks, "added_steps": additions}
    if mail_reviews is not None:
        result["native_reviews"] = mail_reviews
    return result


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
        "retired_and_replaced_steps": sum(step["change"] == "retired-and-replaced"
                                          for c in mappings for step in c["steps"]),
        "migrated_steps": sum(step["change"] == "migrated" for c in mappings for step in c["steps"]),
    }
    if full:
        report["mappings"] = mappings
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="Include per-step and checkpoint mapping")
    args = parser.parse_args()
    print(json.dumps(audit(args.full), indent=2, sort_keys=True))
