"""Download exactly one native shard's signed inputs, sharing listings and ETags."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from typing import NamedTuple
import zipfile

from ci_live_shards import GitHubArtifacts
from qa_ui_auto.ci_lanes import APPLE_HOSTS, MODULES


PLATFORMS = {"linux-x86_64": "linux", "windows-x86_64": "windows",
             "darwin-aarch64": "macos", "darwin-x86_64": "macos"}
FAILED = {"failure", "cancelled", "timed_out", "startup_failure", "action_required", "stale"}


class Package(NamedTuple):
    name: str
    path: Path
    caller: str
    signer: str

    @property
    def builder(self) -> str:
        return self.signer.replace(" / Sign official ", " / Build unsigned ", 1)


def packages(platform: str, key: str, capabilities: list[str]) -> list[Package]:
    os_name = PLATFORMS[platform]
    if not key or not isinstance(capabilities, list):
        raise ValueError("Missing invocation key or invalid shard capabilities")
    result = []
    for cap, (suffix, slug, template) in MODULES.items():
        if cap not in capabilities:
            continue
        caller = template.format(os=os_name)
        name = f"qa-modular-package-{platform}-{key}"
        if cap != "signed-module":
            name += "-" + suffix
        result.append(Package(name, Path(f"qa-ui-auto-report/official-{suffix}-input"),
                              caller, f"{caller} / Sign official {slug} ({platform})"))
    return result


def producer_result(package: Package, jobs: list[dict]) -> str | None:
    """Only the target builder, signer or a shared prerequisite can block this package."""
    prefix = package.caller + " / "
    apple = package.signer.endswith(" (darwin-aarch64)") and any(
        f" / Sign official {slug} (" in package.signer for slug in APPLE_HOSTS)
    # The full, pinned ARM64 matrix defers only four individual signing
    # jobs to one isolated Mac. Their original source/build jobs still gate
    # the corresponding package, and every consumer needs its exact upload.
    batch = next((j for j in jobs if apple and j["name"] == "packages-macos-shared / Sign Apple ARM64 hosts"
                  and j.get("conclusion") != "skipped"), None)
    for job in jobs:
        name = job["name"]
        for outer in ("packages-macos-shared", "packages-macos-independent"):
            name = name.removeprefix(outer + " / ")
        # Matrix callers include the platform in their display name. Keep
        # matching old producer names for existing reusable callers.
        platform = next(os_name for target, os_name in PLATFORMS.items()
                        if package.signer.endswith(f"({target})"))
        qualified = f"{package.caller}-{platform}"
        if name == qualified or name.startswith(qualified + " / "):
            name = package.caller + name[len(qualified):]
        if job["status"] != "completed":
            continue
        conclusion = job["conclusion"]
        if name == package.signer:
            if batch and conclusion == "skipped":
                continue
            return conclusion
        if name == package.caller and conclusion in FAILED | {"skipped"}:
            return conclusion
        if name == package.builder and conclusion in FAILED | {"skipped"}:
            return conclusion
        # Both build and sign matrices are independent by target. Shared source
        # and frontend prerequisites still fail every affected target if broken.
        if name.startswith((prefix + "Build unsigned ", prefix + "Sign official ")):
            continue
        if name.startswith(prefix) and conclusion in FAILED:
            return conclusion
    if batch and batch["status"] == "completed":
        return batch["conclusion"]
    return None


class ShardArtifacts(GitHubArtifacts):
    def __init__(self, repository: str, run_id: str, timeout: int):
        super().__init__(repository, run_id)
        self.deadline = time.monotonic() + timeout

    def request_timeout(self, seconds: int) -> float:
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("Signed artifact deadline exceeded")
        return min(seconds, remaining)

    def pause(self, seconds: int) -> None:
        time.sleep(self.request_timeout(seconds))

    def retry(self, operation, attempts=3):
        for attempt in range(attempts):
            try:
                return operation()
            except (subprocess.CalledProcessError, subprocess.TimeoutExpired, zipfile.BadZipFile) as exc:
                if attempt + 1 == attempts:
                    raise
                delay = 5 * 2 ** attempt
                if isinstance(exc, subprocess.CalledProcessError):
                    headers = (exc.stdout or b"").split(b"\r\n\r\n", 1)[0][:8192]
                    retry = re.search(rb"(?im)^retry-after:\s*(\d+)", headers)
                    reset = re.search(rb"(?im)^x-ratelimit-reset:\s*(\d+)", headers)
                    if retry:
                        delay = max(delay, int(retry[1]))
                    elif reset and re.search(rb"(?im)^x-ratelimit-remaining:\s*0\b", headers):
                        delay = max(delay, int(reset[1]) - int(time.time()) + 1)
                    elif re.search(rb"^HTTP/\S+ (403|429)\b", headers):
                        delay = 60 * 2 ** attempt
                print(f"Retrying GitHub read in {delay}s after {exc}", flush=True)
                self.pause(delay)


def wait_and_download(client: ShardArtifacts, required: list[Package], poll=30, grace=90):
    pending = {item.name: item for item in required}
    completed = {}
    while pending:
        artifacts = client.retry(lambda: client.listing("artifacts"))
        available = {item["name"]: item for item in artifacts if not item["expired"]}
        for name in list(pending):
            if name in available:
                package = pending.pop(name)
                client.retry(lambda: client.download(available[name], package.path), attempts=2)
                print(f"Downloaded {name} into {package.path}", flush=True)
        if not pending:
            return

        jobs = client.retry(lambda: client.listing("jobs"))
        for name, package in pending.items():
            result = producer_result(package, jobs)
            if result == "success":
                # The upload can finish after the artifact snapshot but before the jobs query.
                first_seen = completed.setdefault(name, time.monotonic())
                if time.monotonic() - first_seen >= grace:
                    raise RuntimeError(f"{package.signer} succeeded but {name} is still absent")
            elif result:
                raise RuntimeError(f"Producer for {name} ended with {result} ({package.caller})")
        print("Waiting for " + ", ".join(pending), flush=True)
        client.pause(poll)


def main():
    required = packages(os.environ["QA_MODULE_PLATFORM"], os.environ["QA_ARTIFACT_KEY"],
                        json.loads(os.environ["QA_CAPABILITIES"]))
    client = ShardArtifacts(os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_RUN_ID"],
                            int(os.environ["QA_ARTIFACT_TIMEOUT"]))
    try:
        wait_and_download(client, required)
    except subprocess.CalledProcessError as exc:
        print((exc.stderr or b"").decode(errors="replace"), file=sys.stderr)
        raise


if __name__ == "__main__":
    main()
