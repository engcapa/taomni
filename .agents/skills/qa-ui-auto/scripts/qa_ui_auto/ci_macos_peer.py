"""Wait for one pinned macOS export. The normal installer verifies its contents."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import time

from ci_live_shards import GitHubArtifacts, observation_error
from .ci_macos_host import shared_jobs


def wait_runtime(client: GitHubArtifacts, peer: dict, plan: dict, key: str, *,
                 timeout=90 * 60, sleep=time.sleep, clock=time.monotonic) -> None:
    if client.run_id != plan["run_id"] or not key:
        raise ValueError("runtime lookup requires this invocation's run and artifact key")
    name = f"runtime-{peer['build_id']}-{key}"
    producer = f"execute-macos-native / {peer['producer_id']}"
    deadline = clock() + timeout
    errors = completed = 0
    while clock() < deadline:
        try:
            items = [a for a in client.listing("artifacts") if a["name"] == name and not a.get("expired")]
            if items:
                item = items[0]
                source = item.get("workflow_run") or {}
                if (len(items) != 1 or str(source.get("id")) != plan["run_id"]
                        or source.get("head_sha") != plan["head"] or item.get("expired") is not False
                        or not re.fullmatch(r"sha256:[0-9a-f]{64}", item.get("digest") or "")
                        or item.get("size_in_bytes", 0) <= 0):
                    raise ValueError("ambiguous or invalid runtime metadata for this macOS selection")
                print(f"Ready to download {name} ({item['size_in_bytes']} bytes)")
                return
            jobs = [j for j in client.listing("jobs") if j["name"] == producer
                    and str(j["run_attempt"]) == plan["attempt"] and j["head_sha"] == plan["head"]]
            if jobs and all(j["status"] == "completed" for j in jobs):
                completed += 1
                conclusion = jobs[0]["conclusion"]
                # Allow the listing to catch up after a successful producer.
                if conclusion != "success" or completed >= 3:
                    raise ValueError(f"{producer} ended with {conclusion} without the expected runtime")
            errors = 0
        except (OSError, subprocess.SubprocessError, json.JSONDecodeError) as error:
            errors += 1
            print(f"Runtime listing unavailable: {observation_error(error)}", flush=True)
            if errors >= 5:
                raise RuntimeError("could not observe the macOS runtime producer") from None
        sleep(20)
    raise TimeoutError(f"macOS runtime did not appear within {timeout} seconds")


def main() -> None:
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
    pair = shared_jobs(plan, os.environ.get("QA_SERIAL_REQUESTED") == "true", os.environ["GITHUB_SHA"])
    if (not pair or pair[1] != json.loads(os.environ["QA_SERIAL_MATRIX"])
            or plan["run_id"] != os.environ["GITHUB_RUN_ID"]
            or plan["attempt"] != os.environ["GITHUB_RUN_ATTEMPT"]):
        raise SystemExit("macOS runtime consumer disagrees with this invocation's selection")
    client = GitHubArtifacts(os.environ["GITHUB_REPOSITORY"], plan["run_id"])
    wait_runtime(client, pair[1], plan, os.environ["QA_ARTIFACT_KEY"])


if __name__ == "__main__":
    main()
