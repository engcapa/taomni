"""Reuse the producer's allocation for verified macOS selections."""
import json
import os
from pathlib import Path
import re
import sys

from .ci_sharding import ARM64_CAPABILITIES as ARM64_CAPABILITIES
from .ci_sharding import MATRIX_FIELDS, fits_arm64, use_arm64_peer, validate_partition

MATCH = ("runner", "arch", "mode", "platform_key", "capabilities", "selected_ids",
         "case_digests", "linux_profile", "linux_wrapper", "cache_key", "workers")
CAPABILITIES = {"display", "release", "secret-service", "signed-mail"}


def compact_request(args):
    """Only pinned, exact native diagnostics can trade parallelism for one allocation."""
    if os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("QA_SERIAL_REQUESTED") != "true":
        return False
    return (args.scope == "selected" and getattr(args, "event_name", "") == "workflow_dispatch"
            and getattr(args, "exact_cases", False) and bool(args.case_ids)
            and not args.tags and not args.features and not getattr(args, "base", "")
            and getattr(args, "native_release", False))


def serial_matrix(plan, requested, expected_sha):
    if (not requested or plan.get("scope") != "selected"
            or not re.fullmatch(r"[0-9a-f]{40}", expected_sha or "")
            or plan.get("head") != expected_sha):
        return None
    def selected(key):
        return [e for e in plan[key] if e["platform_key"] == "macos" and e["mode"] == "native"]
    jobs, builds = selected("entries"), selected("builds")
    if len(jobs) != 1 or len(builds) != 1:
        return None
    job, build = jobs[0], builds[0]
    intel = (job["runner"] == "macos-15-intel" and job["arch"] == "X64"
             and set(job["capabilities"]) <= CAPABILITIES)
    arm = (fits_arm64(job, job.get("estimated_seconds", 0))
           and job["runner"] == plan.get("macos_runner")
           and job["build_id"] == "native-build-macos-arm64-release"
           and not plan.get("paired_selection") and not plan.get("module_profile"))
    if (not (intel or arm) or build.get("profile") != "release" or job["id"] == build["id"]
            or job["build_id"] != build["id"] or build["build_id"] != build["id"]
            or "release" not in job["capabilities"] or job["workers"] != 1
            or not job["selected_ids"] or len(job["selected_ids"]) != len(set(job["selected_ids"]))
            or set(job["selected_ids"]) != set(job["case_digests"])
            or not all(re.fullmatch(r"[0-9a-f]{64}", d) for d in job["case_digests"].values())
            or any(job.get(k) != build.get(k) for k in MATCH)):
        return None
    return {**{k:job[k] for k in MATRIX_FIELDS}, "profile":build["profile"]}


def shared_jobs(plan, requested, expected_sha):
    """Bind both consumers to the one original build, without modifying the plan."""
    if (not requested or plan.get("scope") != "selected" or plan.get("native_release") is not True
            or not re.fullmatch(r"[0-9a-f]{40}", expected_sha or "") or plan.get("head") != expected_sha
            or plan.get("paired_selection") or plan.get("module_profile")):
        return None
    entries = plan["entries"]
    jobs = [e for e in entries if e["platform_key"] == "macos" and e["mode"] == "native"]
    builds = [b for b in plan["builds"] if b["platform_key"] == "macos"]
    if len(jobs) != 2 or len(builds) != 1:
        return None
    first, second = jobs
    seconds = sum(e.get("estimated_seconds", 0) for e in jobs)
    if not use_arm64_peer(entries, seconds):
        return None
    try:
        validate_partition(plan["groups"], entries)
    except ValueError:
        return None
    for index, job in enumerate(jobs):
        if (not fits_arm64(job, job["estimated_seconds"]) or job["runner"] != plan.get("macos_runner")
                or job["group_id"] != "macos-native" or job["id"] != f"macos-native-shard-{index + 1}"
                or job["shard_count"] != 2 or job["shard_index"] != index or job["workers"] != 1
                or job["build_id"] != "native-build-macos-arm64-release" or job.get("signed_mail_build")
                or not job["selected_ids"] or set(job["selected_ids"]) != set(job["case_digests"])
                or not all(re.fullmatch(r"[0-9a-f]{64}", d) for d in job["case_digests"].values())
                or any(job[k] != first[k] for k in ("platform", "cache_key", "linux_profile", "linux_wrapper"))):
            return None
    capabilities = sorted(set(first["capabilities"]) | set(second["capabilities"]))
    expected = dict(first, id=first["build_id"], profile="release", capabilities=capabilities,
                    rdp_unit_contracts=any(e["rdp_unit_contracts"] for e in jobs))
    if builds[0] != expected:
        return None
    producer = {k: first[k] for k in MATRIX_FIELDS}
    peer = {k: second[k] for k in MATRIX_FIELDS}
    return dict(producer, profile="release", build_capabilities=capabilities), dict(peer, producer_id=first["id"])


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("plan", "verify"):
        raise SystemExit("expected plan or verify")
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_text())
    requested = os.environ.get("QA_SERIAL_REQUESTED") == "true"
    sha = os.environ.get("QA_SERIAL_SHA")
    job = serial_matrix(plan, requested, sha)
    pair = shared_jobs(plan, requested, sha) if job is None else None
    if pair:
        job = pair[0]
    if sys.argv[1] == "verify":
        if requested and plan.get("scope") == "all":
            from .ci_macos_browser import expected_producer
            if (sha == os.environ["GITHUB_SHA"] and plan["run_id"] == os.environ["GITHUB_RUN_ID"]
                    and plan["attempt"] == os.environ["GITHUB_RUN_ATTEMPT"]):
                job = expected_producer(plan, sha, json.loads(os.environ["QA_SERIAL_MATRIX"]))
        if job is None or job != json.loads(os.environ["QA_SERIAL_MATRIX"]):
            raise SystemExit("serial macOS producer or execution identity disagrees with the original selection")
        return
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        stream.write("enabled=" + ("true" if job else "false") + "\n")
        stream.write("matrix=" + json.dumps({"include":[job] if job else []},separators=(",",":")) + "\n")
        peer = json.dumps({"include": [pair[1]]}, separators=(",", ":")) if pair else ""
        stream.write(f"peer={peer}\n")


if __name__ == "__main__":
    main()
