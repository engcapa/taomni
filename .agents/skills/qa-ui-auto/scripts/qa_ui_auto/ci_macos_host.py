"""One allocation for a single exact macOS shard; selections stay independent.

No new runner, permissions, artifacts, cases, reusable-runtime rules or source
identities are invented. Unsupported inputs use the regular separate jobs.
"""
import json
import os
from pathlib import Path
import re
import sys

MATRIX_FIELDS = ("id", "build_id", "runner", "arch", "mode", "platform_key",
                 "capabilities", "linux_profile", "linux_wrapper", "cache_key",
                 "rdp_unit_contracts", "workers")
MATCH = ("runner", "arch", "mode", "platform_key", "capabilities", "selected_ids",
         "case_digests", "linux_profile", "linux_wrapper", "cache_key", "workers")
CAPABILITIES = {"display", "release", "secret-service", "signed-mail"}
ARM64_CAPABILITIES = {"display", "release", "secret-service", "ssh", "mysql", "rdp",
                      "audio", "java", "java-bundles", "legacy-mail-imap"}
ARM64_SERIAL_SECONDS = 30 * 60


def compact_request(args):
    """Only pinned, exact native diagnostics can trade parallelism for one allocation."""
    if os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("QA_SERIAL_REQUESTED") != "true":
        return False
    return (args.scope == "selected" and getattr(args, "event_name", "") == "workflow_dispatch"
            and getattr(args, "exact_cases", False) and bool(args.case_ids)
            and not args.tags and not args.features and not getattr(args, "base", "")
            and getattr(args, "native_release", False))


def fits_arm64(entry, seconds):
    return (entry["platform_key"] == "macos" and entry["mode"] == "native"
            and entry["runner"] in {"macos-15", "macos-26"} and entry["arch"] == "ARM64"
            and 0 < seconds <= ARM64_SERIAL_SECONDS
            and {"display", "release"} <= set(entry["capabilities"]) <= ARM64_CAPABILITIES)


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


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("plan", "verify"):
        raise SystemExit("expected plan or verify")
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_text())
    job = serial_matrix(plan, os.environ.get("QA_SERIAL_REQUESTED") == "true", os.environ.get("QA_SERIAL_SHA"))
    if sys.argv[1] == "verify":
        if job is None or job != json.loads(os.environ["QA_SERIAL_MATRIX"]):
            raise SystemExit("serial macOS producer or execution identity disagrees with the original selection")
        return
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        stream.write("enabled=" + ("true" if job else "false") + "\n")
        stream.write("matrix=" + json.dumps({"include":[job] if job else []},separators=(",",":")) + "\n")


if __name__ == "__main__":
    main()
