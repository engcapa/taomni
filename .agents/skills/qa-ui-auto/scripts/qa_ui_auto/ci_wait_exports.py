"""Observe exact invocation artifacts before starting an independent consumer."""
from __future__ import annotations

import json
import re
import subprocess
import time

from ci_live_shards import GitHubArtifacts, observation_error


def wait_for_exports(client: GitHubArtifacts, plan: dict, producers: dict[str, str], *,
                     timeout: int, interval=20, sleep=time.sleep, clock=time.monotonic) -> None:
    if client.run_id != plan["run_id"]:
        raise ValueError("artifact lookup requires this invocation's run")
    deadline = clock() + timeout
    errors = 0
    settled = {}
    pending = producers.copy()
    while pending and clock() < deadline:
        try:
            ready = set()
            for item in client.listing("artifacts"):
                name = item["name"]
                if name not in pending or item.get("expired"):
                    continue
                source = item.get("workflow_run") or {}
                if (name in ready or str(source.get("id")) != plan["run_id"]
                        or source.get("head_sha") != plan["head"] or item.get("expired") is not False
                        or not re.fullmatch(r"sha256:[0-9a-f]{64}", item.get("digest") or "")
                        or item.get("size_in_bytes", 0) <= 0):
                    raise ValueError(f"ambiguous or invalid artifact metadata for {name}")
                ready.add(name)
            for name in sorted(ready):
                print(f"Ready to download {name}", flush=True)
                del pending[name]
            if not pending:
                return
            jobs = client.listing("jobs")
            for name, producer in pending.items():
                relevant = [j for j in jobs if j["name"] == producer
                            and str(j["run_attempt"]) == plan["attempt"] and j["head_sha"] == plan["head"]]
                if relevant and all(j["status"] == "completed" for j in relevant):
                    settled[name] = settled.get(name, 0) + 1
                    conclusion = relevant[0]["conclusion"]
                    # Allow the listing to catch up after a successful producer.
                    if conclusion != "success" or settled[name] >= 3:
                        raise ValueError(f"{producer} ended with {conclusion} without {name}")
            errors = 0
        except (OSError, subprocess.SubprocessError, json.JSONDecodeError) as error:
            errors += 1
            print(f"Artifact listing unavailable: {observation_error(error)}", flush=True)
            if errors >= 5:
                raise RuntimeError("could not observe the required artifact producers") from None
        sleep(interval)
    if pending:
        raise TimeoutError(f"Missing artifacts after {timeout} seconds: {', '.join(sorted(pending))}")
