"""Bind supporting job failures to the aggregate without changing any shard evidence."""
import json
import os
from pathlib import Path
import sys


def distributed_shards(plan, outputs):
    """Only retire the extra job for two exact, independently verifiable assignments."""
    if (not plan or outputs.get("macos_native_browser") != "true" or outputs.get("macos_extra")
            or outputs.get("macos_apple_batch") != "true" or not outputs.get("macos_batch")
            or not outputs.get("macos_shared") or not outputs.get("macos_independent")):
        return {}
    from .ci_macos_browser import host_sequences
    assignments = host_sequences(plan, os.environ["GITHUB_SHA"])
    if not assignments:
        return {}
    result = {}
    for field, job, pair in zip(("macos_host_matrix", "macos_early"),
                                ("macos-hosts", "execute-macos-native"), assignments, strict=True):
        try:
            matrix = json.loads(outputs.get(field) or "null")
        except (TypeError, ValueError):
            return {}
        if matrix != {"include": [pair]}:
            return {}
        native = [pair, pair["next_pair"]]
        if pair.get("browsers_first"):
            order = [p["followup"] for p in native] + native
        else:
            order = [row for p in native for row in (p, p["followup"])]
        result[job] = [row["id"] for row in order]
    return result


def main():
    needs = json.loads(os.environ["QA_JOB_RESULTS"])
    jobs = {name: job["result"] for name, job in needs.items()}
    outputs = needs.get("plan", {}).get("outputs") or {}
    required = {"macos-hosts"} if os.environ.get("QA_MACOS_BATCH_REQUIRED") == "true" else set()
    selection = Path("qa-ui-auto-report/selection.json")
    plan = json.loads(selection.read_bytes()) if selection.is_file() else {}
    scope = plan.get("scope")
    distributed = distributed_shards(plan, outputs)
    if outputs.get("has_contracts") == "true":
        required.add("native-contracts")
    if scope in {"all", "smoke", "impacted"}:
        required.update({"tool-contracts", "frontend-contracts"})
    if scope == "all" and os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch":
        required.add("sftp-contracts")
    if scope == "selected" and outputs.get("has_native") == "true":
        required.add("selected-build-checks")
    if os.environ.get("QA_LINUX_OVERLAP_REQUIRED") == "true":
        required.add("execute-linux-native-overlap")
    if outputs.get("linux_after_browser"):
        required.add("execute-linux-native-after-browser")
    if outputs.get("windows_browser"):
        required.update({"execute-browser", "execute-windows-browser"})
    if outputs.get("macos_batch"):
        required.update({"macos-exports", "macos-hosts"})
    if outputs.get("macos_apple_batch") == "true":
        required.add("packages-macos-shared")
    if outputs.get("macos_native_browser") == "true":
        required.add("execute-macos-native")
        if not distributed:
            required.add("execute-macos-native-extra")
    if outputs.get("macos_peer_matrix"):
        required.add("execute-macos-native-peer")
    for platform in ("linux", "windows", "macos"):
        for phase in ("shared", "independent"):
            if outputs.get(f"{platform}_{phase}"):
                required.add(f"packages-{platform}-{phase}")
    failures = {name for name, status in jobs.items() if status not in ("success", "skipped")}
    failures.update(name for name in required if jobs.get(name) != "success")
    missing = {}
    if outputs.get("macos_apple_batch") == "true":
        signing = needs.get("packages-macos-shared", {}).get("outputs") or {}
        if signing.get("apple_signed") != "true":
            missing["packages-macos-shared"] = ["apple_signed"]
            failures.add("packages-macos-shared")
    checks = {"macos-hosts": ("runtime_ready", "hosts_built"),
              "macos-exports": ("runtime_ready", "hosts_ready")}
    if distributed:
        # The first gate releases the unsigned peer. The package workflow
        # must independently verify the runtime AND all candidate uploads.
        checks["packages-macos-shared"] = checks["macos-exports"]
        checks["macos-exports"] = ("runtime_ready",)
        if jobs.get("execute-macos-native-extra") != "skipped":
            failures.add("execute-macos-native-extra")
    for name, keys in checks.items():
        if name in required:
            exports = needs.get(name, {}).get("outputs") or {}
            absent = [key for key in keys if exports.get(key) != "true"]
            if absent:
                missing.setdefault(name, []).extend(absent)
                failures.add(name)
    root = Path("qa-ui-auto-report")
    path = root / "ci-summary.json"
    if path.is_file():
        result = json.loads(path.read_bytes())
        result["job_results"] = jobs
        if distributed:
            expected = {e["id"]: len(e["selected_ids"]) for e in plan["entries"]}
            reported = {e["id"]: sum(e["counts"].values()) for e in result["entries"] if not e["errors"]}
            for name, labels in distributed.items():
                absent = [label for label in labels if reported.get(label) != expected[label]]
                if absent:
                    failures.add(name)
                    missing.setdefault(name, []).extend(absent)
            result["macos_shards_by_job"] = distributed
        for name in sorted(failures):
            result["passed"] = result["report_ok"] = False
            message = f"Workflow job failed: {name} ({jobs.get(name, 'missing')})"
            if name in missing:
                message += f". Missing successful exports: {', '.join(missing[name])}"
            result["infrastructure_errors"].append({"entry": name, "message": message})
            result["failures"].append({"entry": name, "group_id": name,
                                       "case": "infrastructure", "message": message})
        path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    text = "\nSupporting jobs: " + ", ".join(f"{name}={status}" for name, status in jobs.items()) + "\n"
    for target in (root / "summary.md", Path(os.environ["GITHUB_STEP_SUMMARY"])):
        with target.open("a", encoding="utf-8") as stream:
            stream.write(text)
    return int(bool(failures) or not path.is_file())


def require_complete() -> int:
    root = Path('qa-ui-auto-report')
    result = json.loads((root / 'ci-summary.json').read_text(encoding='utf-8'))
    execution_ok = result.get('report_ok') is True and isinstance(result.get('passed'), bool)
    all_cases_passed = result.get('passed') is True
    text = (
        '\n## Final QA status\n\n'
        f"- Workflow execution: {'COMPLETE' if execution_ok else 'INCOMPLETE'}\n"
        f"- All planned cases passed: {'YES' if all_cases_passed else 'NO — review failures and skips'}\n"
        '- A complete workflow is not an all-cases pass; inspect the original reports.\n'
    )
    print(text)
    for target in (root / 'summary.md', Path(os.environ['GITHUB_STEP_SUMMARY'])):
        with target.open('a', encoding='utf-8') as stream:
            stream.write(text)
    return int(not execution_ok)


if __name__ == "__main__":
    if sys.argv[1:] == ["verify"]:
        raise SystemExit(require_complete())
    if len(sys.argv) != 1:
        raise SystemExit("expected no arguments or verify")
    raise SystemExit(main())
