"""Pair complete macOS browser shards for the duration of one hosted allocation."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

from .ci_macos_host import MATRIX_FIELDS

_PREVIEWS = {f"taoffice-{slug}" for slug in (
    "excel", "image", "pdf", "ppt", "project", "video", "visio", "word",
)}
_SERIAL = {"ssh", "ssh_posix", "vnc"}
_MAX_PAIR_SECONDS = 4 * 60 * 60


def pair_browser(plan, workflow_sha):
    """Keep three parallel shards and one fixture shard on two sequential queues."""
    if (plan["scope"] != "all" or plan["head"] != workflow_sha
            or not re.fullmatch(r"[0-9a-f]{40}", workflow_sha or "")
            or plan["macos_runner"] not in {"macos-15", "macos-26"}
            or plan.get("paired_selection") or plan.get("module_profile")):
        return []
    rows = [e for e in plan["entries"] if e["platform_key"] == "macos" and e["mode"] == "browser"]
    if len(rows) != 4 or {e["id"] for e in rows} != {f"macos-browser-shard-{i}" for i in range(1, 5)}:
        return []
    parallel, serial = [], []
    for e in rows:
        if (e["runner"] != plan["macos_runner"] or e["arch"] != "ARM64" or e["build_id"]
                or e["group_id"] != "macos-browser" or not e["selected_ids"]
                or not 0 < e["estimated_seconds"] <= _MAX_PAIR_SECONDS):
            return []
        caps = set(e["capabilities"])
        if e["workers"] == 2 and caps <= _PREVIEWS:
            parallel.append(e)
        elif e["workers"] == 1 and caps and caps <= _SERIAL:
            serial.append(e)
        else:
            return []
    if len(parallel) != 3 or len(serial) != 1:
        return []
    parallel.sort(key=lambda e: (-e["estimated_seconds"], e["id"]))
    # The fixture shard comes last on its runner. No SSH account or VNC
    # service is ever shared by concurrent browser shards.
    def matrix(entry):
        return {k: entry[k] for k in MATRIX_FIELDS}
    paired = []
    for first, second in ((parallel[0], serial[0]), (parallel[1], parallel[2])):
        if first["estimated_seconds"] + second["estimated_seconds"] > _MAX_PAIR_SECONDS:
            return []
        paired.append({**matrix(first), "followup": matrix(second)})
    return paired


def verify_pair(plan, pair, sha, run, attempt):
    if (plan["run_id"], plan["attempt"]) != (run, attempt) or pair not in pair_browser(plan, sha):
        raise ValueError("macOS browser pair differs from the original selection or workflow invocation")


def main():
    env = os.environ
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
    verify_pair(plan, json.loads(env["QA_BROWSER_PAIR"]), env["GITHUB_SHA"],
                env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"])


if __name__ == "__main__":
    main()
