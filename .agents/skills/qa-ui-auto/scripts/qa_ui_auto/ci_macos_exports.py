"""Release Mac consumers on verified invocation uploads while the producer keeps testing."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

from ci_live_shards import GitHubArtifacts
from .ci_lanes import macos_batch
from .ci_macos_browser import expected_producer
from .ci_wait_exports import wait_for_exports


def verify_selection(plan, *, sha, run, attempt, key, producer):
    if ((plan["head"], plan["run_id"], plan["attempt"]) != (sha, run, attempt)
            or not re.fullmatch(r"[0-9a-f]{32}", key)):
        raise ValueError("ARM64 exports require this invocation and selection")
    batch = macos_batch(plan, key, sha)
    if not batch:
        raise ValueError("no ARM64 host batch in the selected build")
    build, = [b for b in plan["builds"] if b["platform_key"] == "macos"]
    label = build["id"]
    if producer is not None:
        if producer != expected_producer(plan, sha, producer):
            raise ValueError("unexpected producer or browser follow-up")
        pairs = [producer]
        if "next_pair" in producer:
            pairs.append(producer["next_pair"])
        label = " + ".join(row["id"] for pair in pairs for row in (pair, pair["followup"]))
    hosts = {f"unsigned-module-{recipe['platform']}-{recipe['key']}" for recipe in batch.values()}
    if len(hosts) != len(batch):
        raise ValueError("duplicate ARM64 candidate artifact name")
    return "macos-hosts / " + label, hosts, f"runtime-{build['id']}-{key}"


def publish_ready(name):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"{name}=true", file=output)


def observe(client, plan, name, hosts, runtime, *, publish=publish_ready, runtime_only=False, **options):
    # A missing host must still let independent consumers use a successful
    # runtime. Content, binary variants and signatures are checked by each
    # original consumer. The final aggregate also requires the producer job.
    wait_for_exports(client, plan, {runtime: name}, timeout=120 * 60, interval=45, **options)
    publish("runtime_ready")
    if runtime_only:
        return
    wait_for_exports(client, plan, dict.fromkeys(hosts, name), timeout=75 * 60, interval=45, **options)
    publish("hosts_ready")


def main():
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
    env = os.environ
    matrix = json.loads(env["QA_HOST_MATRIX"]) if env.get("QA_HOST_MATRIX") else None
    producer = None
    if matrix is not None:
        producer, = matrix["include"]
        if not isinstance(producer, dict):
            raise ValueError("invalid ARM64 producer")
    exports = verify_selection(plan, sha=env["GITHUB_SHA"], run=env["GITHUB_RUN_ID"],
                               attempt=env["GITHUB_RUN_ATTEMPT"], key=env["QA_ARTIFACT_KEY"],
                               producer=producer)
    client = GitHubArtifacts(env["GITHUB_REPOSITORY"], plan["run_id"])
    runtime_only = env.get("QA_RUNTIME_ONLY") == "true"
    if runtime_only and (not producer or "next_pair" not in producer):
        raise ValueError("early runtime admission requires both signed pairs on the original hosts")
    observe(client, plan, *exports, runtime_only=runtime_only)


if __name__ == "__main__":
    main()
