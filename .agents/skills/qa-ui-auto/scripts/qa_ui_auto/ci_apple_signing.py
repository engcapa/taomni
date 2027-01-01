"""Reconstruct the approved Apple signing inputs from the immutable full QA plan."""
from __future__ import annotations

import json
import os
from pathlib import Path
import platform
import re
import subprocess

from .ci_lanes import APPLE_HOSTS, apple_recipes, lanes, macos_batch
from .ci_macos_browser import producer_pair


def admission(plan, *, sha, workflow, run, attempt, runner, key, matrix, builds):
    if (sha != workflow or (plan["head"], plan["run_id"], plan["attempt"]) != (sha, run, attempt)
            or runner not in {"macos-15", "macos-26"} or plan["macos_runner"] != runner
            or not re.fullmatch(r"[0-9a-f]{32}", key) or not producer_pair(plan, sha)):
        raise ValueError("expected a pinned full ARM64 signing invocation")
    expected = [{k: v for k, v in row.items() if k not in {"selected_ids", "case_digests"}}
                for row in plan["builds"] if row["platform_key"] == "macos"]
    if builds != {"include": expected} or len(expected) != 1:
        raise ValueError("build selection differs from the signed target")
    batch = macos_batch(plan, key, sha)
    shared = lanes(plan, "macos", key)["shared"]
    planned = [dict(row, staged=row["module"] in batch) for row in shared]
    if matrix != {"include": planned}:
        raise ValueError("unexpected shared macOS package selection")
    recipes = apple_recipes(shared, batch)
    if set(recipes) != APPLE_HOSTS:
        raise ValueError("incomplete Apple signing set")
    return recipes


def main():
    env = os.environ
    if (platform.system() != "Darwin" or platform.machine().lower() != "arm64"
            or subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != env["QA_WORKFLOW_SHA"]):
        raise ValueError("expected the trusted workflow checkout on an Apple Silicon Mac")
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
    recipes = admission(plan, sha=env["GITHUB_SHA"], workflow=env["QA_WORKFLOW_SHA"],
                        run=env["GITHUB_RUN_ID"], attempt=env["GITHUB_RUN_ATTEMPT"],
                        runner=env["QA_SIGNING_RUNNER"], key=env["QA_ARTIFACT_KEY"],
                        matrix=json.loads(env["QA_SHARED_MATRIX"]), builds=json.loads(env["QA_NATIVE_BUILDS"]))
    with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        for slug, recipe in sorted(recipes.items()):
            print(f"{slug}=" + json.dumps(recipe, separators=(",", ":")), file=stream)
        print("modules=" + " ".join(sorted(recipes)), file=stream)
        print("lifecycle=" + " ".join(sorted(s for s, v in recipes.items() if v["lifecycle"])), file=stream)


if __name__ == "__main__":
    main()
