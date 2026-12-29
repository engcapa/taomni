"""Bind supporting job failures to the aggregate without changing any shard evidence."""
import json
import os
from pathlib import Path


def main():
    needs = json.loads(os.environ["QA_JOB_RESULTS"])
    jobs = {name: job["result"] for name, job in needs.items()}
    outputs = needs.get("plan", {}).get("outputs") or {}
    required = {"macos-hosts"} if os.environ.get("QA_MACOS_BATCH_REQUIRED") == "true" else set()
    if os.environ.get("QA_LINUX_OVERLAP_REQUIRED") == "true":
        required.add("execute-linux-native-overlap")
    for platform in ("linux", "windows", "macos"):
        for phase in ("shared", "independent"):
            if outputs.get(f"{platform}_{phase}"):
                required.add(f"packages-{platform}-{phase}")
    failures = {name for name, status in jobs.items() if status not in ("success", "skipped")}
    failures.update(name for name in required if jobs.get(name) != "success")
    missing = []
    if "macos-hosts" in required:
        exports = needs.get("macos-hosts", {}).get("outputs") or {}
        missing = [key for key in ("runtime_ready", "hosts_built") if exports.get(key) != "true"]
        if missing:
            failures.add("macos-hosts")
    root = Path("qa-ui-auto-report")
    path = root / "ci-summary.json"
    if path.is_file():
        result = json.loads(path.read_bytes())
        result["job_results"] = jobs
        for name in sorted(failures):
            result["passed"] = result["report_ok"] = False
            message = f"Workflow job failed: {name} ({jobs.get(name, 'missing')})"
            if name == "macos-hosts" and missing:
                message += f". Missing successful exports: {', '.join(missing)}"
            result["infrastructure_errors"].append({"entry": name, "message": message})
            result["failures"].append({"entry": name, "group_id": name,
                                       "case": "infrastructure", "message": message})
        path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    text = "\nSupporting jobs: " + ", ".join(f"{name}={status}" for name, status in jobs.items()) + "\n"
    for target in (root / "summary.md", Path(os.environ["GITHUB_STEP_SUMMARY"])):
        with target.open("a", encoding="utf-8") as stream:
            stream.write(text)
    return int(bool(failures) or not path.is_file())


if __name__ == "__main__":
    raise SystemExit(main())
