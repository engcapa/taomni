"""Review map for the Core HTML owner and DEC-04 network retirement.

The ledger lists only changed fields, changed step pairs, inserted runs and
amended requirements. Unlisted inputs must still match the frozen case.
The runtime and platform results are separate from this static comparison.
"""
from __future__ import annotations

import json
from pathlib import Path


CASES = frozenset(f"TC-BROWSER-{suffix}" for suffix in ("002", "004", "008", "011", "017", "070", "071"))

# An obsolete offer or approval has no equivalent interactive control.
# Keep its denial, offline status, ownership and byte checks explicit.
ADDITIONAL_CHECKS = {
    # Core has no identity route editor. Preserve both transitions against
    # the application route, with exact receipts and an unchanged live draft.
    "TC-BROWSER-008": {
        240: [238, 251], 241: [244, 247, 250, 257], 242: [247, 250, 268, 269],
        257: [268, 269], 258: [271, 272, 279], 259: [272, 282, 283, 284],
    },
    "TC-BROWSER-002": {
        148: [152, 153, 155, 159, 163, 165, 167, 168, 169],
        169: [174, 175, 176, 180, 182, 189, 190, 193],
    },
    "TC-BROWSER-070": {
        15: [16, 18, 19], 16: [18, 19], 17: [19], 18: [16, 19],
        19: [18], 20: [19], 21: [23, 25, 26], 22: [26], 23: [25, 29],
    },
    "TC-BROWSER-071": {
        15: [16, 18, 19], 16: [18, 19], 17: [19], 18: [19, 27],
        19: [27, 28], 20: [26, 27, 29], 21: [28, 29], 22: [27],
        23: [27, 28, 39], 24: [29, 38], 25: [44, 45], 26: [49, 50, 51],
    },
}


def compare_documents(original, candidate, digest, require, passive_frame):
    name = original["id"]
    data = json.loads(Path(__file__).with_name("document_retention.json").read_text(encoding="utf8"))[name]

    def check_fields(before, after, ignored, changes):
        require(before.keys() == after.keys(), f"{name}: changed fields")
        require(changes.keys() <= before.keys() - ignored, f"{name}: unmatched field pin")
        for field in before.keys() - ignored:
            a, b = digest(before[field]), digest(after[field])
            require([a, b] == changes[field] if field in changes else a == b, f"{name}: changed {field}")

    check_fields(original, candidate, {"steps", "verification"}, data["headers"])
    old, new = original["verification"], candidate["verification"]
    check_fields(old, new, {"requirements"}, data["reviews"])
    steps, actual = original["steps"], candidate["steps"]
    require([len(steps), len(actual)] == data["lengths"], f"{name}: unexpected step count")
    mapping, inserted, details = {}, [], []
    changes = {int(i): value for i, value in data["changes"].items()}
    additions = {int(i): value for i, value in data["insertions"].items()}
    require(set(changes) | set(additions) <= set(range(1, len(steps) + 1)), f"{name}: unknown step pin")
    if name == "TC-BROWSER-008":
        require(14 not in changes, f"{name}: duplicate thumbnail review")
        changes[14] = list(passive_frame)
    for i, before in enumerate(steps, 1):
        j = i + len(inserted)
        mapping[i] = j
        a, b = digest(before), digest(actual[j - 1])
        require([a, b] == changes[i] if i in changes else a == b, f"{name}: unreviewed step {i} -> {j}")
        kind = "preserved"
        if i in changes:
            if name == "TC-BROWSER-008" and i == 14:
                kind = "strengthened"
            elif name in ("TC-BROWSER-070", "TC-BROWSER-071") and i >= 15:
                kind = "retired-and-replaced"
            else:
                kind = "migrated"
        details.append({
            "original": i, "current": j, "verb": next(iter(before)), "change": kind,
            "current_verb": next(iter(actual[j - 1])), "original_sha256": a, "current_sha256": b,
            "also_verified_by": ADDITIONAL_CHECKS.get(name, {}).get(i, []),
        })
        if i in additions:
            n, expected = additions[i]
            require(n > 0 and digest(actual[j:j + n]) == expected,
                    f"{name}: changed additional steps after {i}")
            inserted.extend(range(j + 1, j + 1 + n))
    require(len(mapping) + len(inserted) == len(actual), f"{name}: unmapped actions")

    checks = []
    pins = data["requirements"]
    require(len(old["requirements"]) == len(new["requirements"]), f"{name}: changed requirement count")
    require(pins.keys() <= {r["id"] for r in old["requirements"]}, f"{name}: unknown requirement pin")
    for before, after in zip(old["requirements"], new["requirements"], strict=True):
        key = before["id"]
        a, b = digest(before), digest(after)
        require(after["id"] == key and ([a, b] == pins[key] if key in pins else a == b),
                f"{name}: changed requirement {key}")
        current = {item["step"]: item["expectation"] for item in after["checkpoints"]}
        require(len(current) == len(after["checkpoints"]) == len(after["results"]) and
                current.keys() == set(after["results"]), f"{name}: inconsistent results {key}")
        retained, indices = [], set()
        for point in before["checkpoints"]:
            i = point["step"]
            j = mapping[i]
            require(j in current and j not in indices, f"{name}: unmapped or duplicate checkpoint {key}.{i}")
            indices.add(j)
            retained.append({
                "original": i, "current": j, "expectation_sha256": digest(point["expectation"]),
                "current_expectation_sha256": digest(current[j]),
                "also_verified_by": ADDITIONAL_CHECKS.get(name, {}).get(i, []),
            })
        checks.append({"id": key, "checkpoints": retained, "additional_checkpoints": sorted(current.keys() - indices)})
    outcomes = {step for row in new["requirements"] for step in row["results"]}
    for old_step, extra in ADDITIONAL_CHECKS.get(name, {}).items():
        require(old_step in changes and len(set(extra)) == len(extra) and extra and
                all(i in outcomes and 1 <= i <= len(actual) and i != mapping[old_step] for i in extra),
                f"{name}: invalid supplementary checks for step {old_step}")
    return {"id": name, "steps": details, "requirements": checks, "added_steps": inserted}
