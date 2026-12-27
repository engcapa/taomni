"""Verify frontend unit execution separately from product assertion results."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import sys


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def verify(raw, execution, head, run_id, attempt, shard):
    expected = (head, run_id, attempt, str(shard))
    require(tuple(raw.get(key) for key in ("head", "run_id", "run_attempt", "shard")) == expected,
            "frontend unit receipt identity mismatch")
    require(execution.get("log_exit") == 0, "frontend unit log write failed")
    require(raw.get("reason") in ("passed", "failed"), "frontend unit run interrupted or incomplete")
    require(raw.get("unhandled_errors") == [], "frontend unit runner has unhandled errors")
    global_selected = raw["global_selected"]
    selected = raw["selected"]
    modules = raw["modules"]
    require(isinstance(global_selected, list) and bool(global_selected) and len(set(global_selected)) == len(global_selected),
            "frontend unit global selection missing or duplicated")
    require(isinstance(selected, list) and bool(selected) and len(set(selected)) == len(selected),
            "frontend unit selection missing or duplicated")
    require(set(selected).issubset(global_selected), "frontend unit shard includes modules outside global selection")
    require(Counter(selected) == Counter(module["id"] for module in modules),
            "frontend unit selected and executed modules differ")
    totals = dict.fromkeys(("passed", "failed", "skipped"), 0)
    failures = []
    ids = set()
    for module in modules:
        require(module["state"] in totals, "frontend unit module not terminal")
        require(module["errors"] == [], "frontend unit collection or suite setup failed")
        require(module["cases"], "frontend unit selected module has no cases")
        module_failed = False
        for case in module["cases"]:
            require(case["id"] not in ids, "duplicate frontend unit case identity")
            ids.add(case["id"])
            state = case["state"]
            require(state in totals, "frontend unit case not terminal")
            require(module["state"] != "skipped" or state == "skipped", "skipped frontend unit module has executed cases")
            totals[state] += 1
            if state == "failed":
                module_failed = True
                errors = case["errors"]
                require(bool(errors) and all(error["name"] == "AssertionError" for error in errors),
                        "frontend unit failure is not a verified assertion failure")
                failures.append({"entry": f"frontend-unit-shard-{shard}", "group_id": "frontend-unit",
                                 "case": f'{module["file"]} > {case["name"]}',
                                 "message": "\n".join(error["message"] for error in errors)})
        require((module["state"] == "failed") == module_failed,
                "frontend unit module and case failures disagree")
    require(totals["passed"] + totals["failed"] > 0, "frontend unit shard did not execute any cases")
    require(execution["runner_exit"] == (1 if failures else 0), "frontend unit runner exit and cases disagree")
    require(raw["reason"] == ("failed" if failures else "passed"), "frontend unit run reason and cases disagree")
    return {"shard": shard, "modules": len(modules), "totals": totals, "failures": failures}


def merge(root, head, run_id, attempt, expected_shards):
    path = root / "ci-summary.json"
    summary = read(path)
    outcomes = []
    problems = []
    selected_ids = set()
    global_ids = None
    matching_summary = tuple(summary.get(key) for key in ("head", "run_id", "attempt")) == (head, run_id, attempt)
    if not matching_summary:
        problems.append({"entry": "frontend-unit", "message": "QA summary identity mismatch"})
    for shard in range(1, expected_shards + 1) if matching_summary else ():
        directory = root / f"frontend-unit-shard-{shard}"
        try:
            raw = read(directory / "vitest-receipt.json")
            outcome = verify(raw, read(directory / "vitest-execution.json"), head, run_id, attempt, shard)
            this_global = set(raw["global_selected"])
            if global_ids is None:
                global_ids = this_global
            require(this_global == global_ids, "frontend unit global selection differs between shards")
            require(not selected_ids.intersection(raw["selected"]), "frontend unit modules repeated across shards")
            selected_ids.update(raw["selected"])
            outcomes.append(outcome)
        except (OSError, ValueError, KeyError, TypeError) as error:
            problems.append({"entry": f"frontend-unit-shard-{shard}", "message": str(error)})
    if global_ids is not None and selected_ids != global_ids:
        problems.append({"entry": "frontend-unit", "message": f"frontend unit global selection incomplete: {len(global_ids - selected_ids)} unrun modules"})
    summary["frontend_unit"] = outcomes
    summary["frontend_unit_selection"] = {"planned_modules": len(global_ids or ()), "reported_modules": len(selected_ids),
                                          "unrun_modules": len((global_ids or set()) - selected_ids)}
    summary["infrastructure_errors"].extend(problems)
    summary["failures"].extend({**problem, "group_id": "frontend-unit", "case": "infrastructure"}
                               for problem in problems)
    for outcome in outcomes:
        summary["failures"].extend(outcome["failures"])
    if problems:
        summary["report_ok"] = False
    if problems or any(outcome["totals"]["failed"] or outcome["totals"]["skipped"] for outcome in outcomes):
        summary["passed"] = False
    path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    totals = Counter()
    for outcome in outcomes:
        totals.update(outcome["totals"])
    selection = summary["frontend_unit_selection"]
    text = (f"\nFrontend Vitest: {len(outcomes)}/{expected_shards} verified shards; "
            f"{selection['reported_modules']}/{selection['planned_modules']} modules reported; "
            f"{selection['unrun_modules']} unrun; {dict(totals)}; {len(problems)} infrastructure errors.\n")
    for outcome in outcomes:
        for failure in outcome["failures"]:
            text += f"- Frontend unit assertion failed: {failure['case']}\n"
    with (root / "summary.md").open("a", encoding="utf-8") as stream:
        stream.write(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as stream:
            stream.write(text)
    print(text)
    return not problems


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("verify", "merge"))
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--head", required=True)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--attempt", required=True)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--expected-shards", type=int, default=4)
    args = parser.parse_args()
    if args.mode == "merge":
        return 0 if merge(args.root, args.head, args.run_id, args.attempt, args.expected_shards) else 1
    result = verify(read(args.root / "vitest-receipt.json"), read(args.root / "vitest-execution.json"),
                    args.head, args.run_id, args.attempt, args.shard)
    print(json.dumps(result, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
