"""Exact DEC-09 replacements and D-09 owner checks for TC-BROWSER-009.

The frozen baseline comes from check_legacy_qa. Each unchanged action must
match independently. Every approved replacement records both step digests.
Inserted runs and each complete requirement have their own digests.
"""
from pathlib import Path
import json


def compare_link_case(original, candidate, digest, require):
    case_id = "TC-BROWSER-009"
    approved = json.loads(Path(__file__).with_name("web_link_retention.json").read_text(encoding="utf8"))
    headers = approved["approved_headers"]
    require(original.keys() == candidate.keys(), f"{case_id}: unexpected case fields")
    for key in original.keys() - {"steps", "verification"}:
        expected = headers[key] if key in headers else digest(original[key])
        require(digest(candidate[key]) == expected, f"{case_id}: changed {key}")
    before, after = original["verification"], candidate["verification"]
    require(before.keys() == after.keys(), f"{case_id}: unexpected verification fields")
    for key in before.keys() - {"requirements"}:
        expected = approved["native"] if key == "native" else digest(before[key])
        require(digest(after[key]) == expected, f"{case_id}: changed {key}")
    old_steps, new_steps = original["steps"], candidate["steps"]
    require(len(old_steps) == 145 and len(new_steps) == 226, f"{case_id}: unexpected step count")
    replacements = {int(i): pair for i, pair in approved["replaced"].items()}
    additions = {int(i): run for i, run in approved["insertions"].items()}
    mapped, details, inserted = {}, [], []
    for old, frozen in enumerate(old_steps, 1):
        new = old + len(inserted)
        mapped[old] = new
        source, current = digest(frozen), digest(new_steps[new - 1])
        if old in replacements:
            valid = [source, current] == replacements[old]
        else:
            valid = source == current
        require(valid, f"{case_id}: unreviewed step {old} -> {new}")
        details.append({
            "original": old, "current": new, "verb": next(iter(frozen)),
            "change": "migrated" if old in replacements else "preserved",
            "original_sha256": source, "current_sha256": current,
        })
        if old in additions:
            count, expected = additions[old]
            require(digest(new_steps[new:new + count]) == expected,
                    f"{case_id}: altered inserted checks after step {old}")
            inserted.extend(range(new + 1, new + count + 1))
    require(len(mapped) + len(inserted) == len(new_steps), f"{case_id}: unmapped step")

    checks = []
    require(len(after["requirements"]) == len(before["requirements"]) == 4,
            f"{case_id}: requirement count changed")
    for old, revised in zip(before["requirements"], after["requirements"], strict=True):
        key = old["id"]
        require(digest(revised) == approved["requirements"][key],
                f"{case_id}: unreviewed requirement {key}")
        current = {item["step"]: item["expectation"] for item in revised["checkpoints"]}
        retained = []
        for checkpoint in old["checkpoints"]:
            index = checkpoint["step"]
            target = mapped[index]
            require(target in current and target in revised["results"],
                    f"{case_id}: missing {key} checkpoint {index}")
            retained.append({
                "original": index, "current": target,
                "expectation_sha256": digest(checkpoint["expectation"]),
                "current_expectation_sha256": digest(current[target]),
            })
        checks.append({
            "id": key, "checkpoints": retained,
            "additional_checkpoints": sorted(current.keys() - {item["current"] for item in retained}),
        })
    return {
        "id": case_id, "steps": details, "requirements": checks, "added_steps": inserted,
        "open_gate": "04D signed Browser module delivery to the correct online owner",
    }
