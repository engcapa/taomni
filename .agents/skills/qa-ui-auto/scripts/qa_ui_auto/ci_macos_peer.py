"""Wait for one pinned macOS export. The normal installer verifies its contents."""
from __future__ import annotations

import json
import os
from pathlib import Path

from ci_live_shards import GitHubArtifacts
from .ci_macos_host import shared_jobs
from .ci_wait_exports import wait_for_exports


def wait_runtime(client: GitHubArtifacts, peer: dict, plan: dict, key: str, *,
                 timeout=90 * 60, **options) -> None:
    if not key:
        raise ValueError("missing runtime artifact key")
    name = f"runtime-{peer['build_id']}-{key}"
    producer = f"execute-macos-native / {peer['producer_id']}"
    wait_for_exports(client, plan, {name: producer}, timeout=timeout, **options)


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
