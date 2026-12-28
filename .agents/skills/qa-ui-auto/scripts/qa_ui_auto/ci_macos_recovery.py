"""Generate one bounded, same-architecture retry per missing macOS shard."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess

from .ci_retry_pairs import PREFIX

ALTERNATE = {"macos-15": "macos-26", "macos-26": "macos-15"}


def capacity_jobs(jobs, runner, annotations):
    for job in jobs:
        if (runner not in job["labels"] or job.get("runner_name")
                or job.get("conclusion") not in {"cancelled", "abandoned", "failure"}):
            continue
        messages = [row["message"].lower() for row in annotations(job["id"])]
        if any("not acquired by runner" in msg for msg in messages):
            yield job["id"]


def retry_inputs(plan, raw, failures):
    result = json.loads(raw)
    runner = plan["macos_runner"]
    if (not failures or runner not in ALTERNATE or plan.get("paired_selection")
            or plan.get("module_profile") or result.get("report_ok") is not False):
        return
    if any(plan[key] != result[key] for key in ("head", "run_id", "attempt")):
        raise ValueError("summary does not match selection")
    source = dict(head=plan["head"], run=int(plan["run_id"]), attempt=int(plan["attempt"]),
                  summary_sha256="sha256:" + hashlib.sha256(raw).hexdigest())
    missing = {e["id"] for e in result["entries"] if not sum(e["counts"].values())}
    for entry in plan["entries"]:
        if (entry["id"] not in missing or entry["platform_key"] != "macos"
                or entry["runner"] != runner or entry["arch"] != "ARM64"):
            continue
        ids = entry["selected_ids"]
        if not ids or len(ids) > 512:
            continue
        pairs = {"macos/" + entry["mode"]: ids}
        inputs = dict(scope="selected", head=plan["head"], macos_runner=ALTERNATE[runner],
                      platforms="macos", modes=entry["mode"], shards="1", exact_cases="true",
                      case_ids=",".join(ids), base=PREFIX + json.dumps({"from": source, "pairs": pairs},
                                                                     separators=(",", ":")),
                      native_release=str(plan["native_release"]).lower(),
                      modular_rdp_p95=str(plan["modular_rdp_p95"]).lower())
        if len(inputs["base"].encode()) <= 48000 and len(json.dumps(inputs).encode()) <= 65000:
            yield entry["id"], inputs


def main():
    root = Path("qa-ui-auto-report")
    plan = json.loads((root / "selection.json").read_bytes())
    raw = (root / "ci-summary.json").read_bytes()
    if (plan["macos_runner"] not in ALTERNATE or plan.get("paired_selection")
            or plan["head"] != os.environ["GITHUB_SHA"] or json.loads(raw).get("report_ok")):
        return

    def api(resource):
        endpoint = f"repos/{os.environ['GITHUB_REPOSITORY']}/{resource}"
        return json.loads(subprocess.check_output(["gh", "api", endpoint], timeout=25))

    run = f"actions/runs/{plan['run_id']}/attempts/{plan['attempt']}"
    jobs = []
    for page in range(1, 11):
        batch = api(f"{run}/jobs?per_page=100&page={page}")["jobs"]
        jobs.extend(batch)
        if len(batch) < 100:
            break
    failures = list(capacity_jobs(jobs, plan["macos_runner"],
                                  lambda jid: api(f"check-runs/{jid}/annotations")))
    if not failures:
        return
    retries = dict(retry_inputs(plan, raw, failures))
    record = {"unassigned_jobs": failures, "inputs_by_shard": retries}
    (root / "macos-capacity.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as stream:
        print(f"macOS runner allocation failures: {len(failures)}. "
              f"Recovery inputs for {len(retries)} missing shards in macos-capacity.json. "
              "Original outcomes are unchanged.", file=stream)


if __name__ == "__main__":
    main()
