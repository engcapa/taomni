"""Review the single relocated settings group without relaxing the other 063 checks."""

CATEGORY_COUNT = (
    "366e60012f8ab787c5cb7f53222c386e7f7abc2cd173c0210c5967dcc461f5e2",
    "2e1eeca322b4e5aaf8c9813ab6e6b4b606fbdf7bb8d6050f64dbe11a339cca0f",
)
ADDITIONS = "f211781be63e62d56a7a14b12d8a49a5f1381d3ba4136bef27fd92c15c10b867"
V14 = "53ad736fd1824b862f6e5fed70211d747721b7b22df230bd17d000dc48ec7766"


def compare_settings_case(original, candidate, digest, require, remap):
    case_id = "TC-BROWSER-063"
    for field in original.keys() | candidate.keys():
        if field in {"steps", "verification"}:
            continue
        expected = original.get(field)
        if field == "title":
            expected = expected.replace("Seven browser settings groups", "Six browser settings groups")
        require(expected == candidate.get(field), f"{case_id}: changed {field}")
    previous = original["verification"]
    current = candidate["verification"]
    for field in previous.keys() | current.keys():
        if field != "requirements":
            require(previous.get(field) == current.get(field), f"{case_id}: changed {field}")
    before, after = original["steps"], candidate["steps"]
    require(len(before) == 33 and len(after) == 54, f"{case_id}: changed step count")
    additions = [5, 25, *range(35, 54)]
    require(digest([after[i - 1] for i in additions]) == ADDITIONS,
            f"{case_id}: changed deferred loading, committed rename or General checks")
    mapped = dict(zip(range(1, 34), (i for i in range(1, 55) if i not in additions), strict=True))
    steps = []
    for old, new in mapped.items():
        left, right = digest(before[old - 1]), digest(after[new - 1])
        require((left, right) == CATEGORY_COUNT if old == 5 else left == right,
                f"{case_id}: unreviewed step {old} -> {new}")
        steps.append({
            "original": old, "current": new, "verb": next(iter(before[old - 1])),
            "change": "migrated" if old == 5 else "preserved",
            "original_sha256": left, "current_sha256": right,
        })

    require(len(previous["requirements"]) == len(current["requirements"]) == 2,
            f"{case_id}: changed requirement count")
    checks = []
    for old, new in zip(previous["requirements"], current["requirements"], strict=True):
        expected = V14 if old["id"] == "V-14" else digest(remap(old, mapped))
        require(digest(new) == expected, f"{case_id}: changed requirement {old['id']}")
        actual = {c["step"]: c["expectation"] for c in new["checkpoints"]}
        retained = []
        for check in old["checkpoints"]:
            source = check["step"]
            target = mapped[source]
            require(target in new["results"] and target in actual, f"{case_id}: missing checkpoint {source}")
            retained.append({
                "original": source, "current": target,
                "expectation_sha256": digest(check["expectation"]),
                "current_expectation_sha256": digest(actual[target]),
            })
        checks.append({
            "id": old["id"], "checkpoints": retained,
            "additional_checkpoints": sorted(actual.keys() - {item["current"] for item in retained}),
        })
    return {"id": case_id, "steps": steps, "requirements": checks, "added_steps": additions}
