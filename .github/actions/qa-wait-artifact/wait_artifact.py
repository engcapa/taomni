#!/usr/bin/env python3
"""Wait for an artifact produced by another job in the current workflow run.

Signed module packages are produced by optional reusable workflows that may be
skipped, cancelled or slower than the native shards that consume them.  Each
shard therefore waits only for the artifacts named by its own capabilities and
fails immediately when the producing job fails, instead of gating every
platform on a single caller-level `needs` list.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time

MODULE_SUFFIXES = {
    "": "signed-modular-packages",
    "-mfa": "signed-mfa-{os}",
    "-vnc": "signed-vnc-{os}",
    "-rdp": "signed-rdp-{os}",
    "-rdp-server": "signed-rdp-server-{os}",
    "-mail": "signed-mail",
    "-screenshot": "signed-screenshot",
    "-vnc-server": "signed-vnc-server",
    "-servers": "signed-servers",
    "-voice": "signed-voice",
    "-sockscap": "signed-sockscap",
    "-taoffice-video": "signed-taoffice-video",
    "-taoffice-pdf": "signed-taoffice-pdf",
    "-taoffice-excel": "signed-taoffice-excel",
    "-taoffice-word": "signed-taoffice-word",
    "-taoffice-project": "signed-taoffice-project",
    "-taoffice-ppt": "signed-taoffice-ppt",
    "-taoffice-visio": "signed-taoffice-visio",
    "-calculator": "signed-calculator",
    "-taoffice-image": "signed-taoffice-image",
}
PLATFORM_OS = {"linux-x86_64": "linux", "windows-x86_64": "windows",
               "darwin-aarch64": "macos", "darwin-x86_64": "macos"}


def producing_job_prefix(artifact_name: str) -> str | None:
    """Return the job-name prefix that creates the named artifact, if known."""
    for platform, os_name in PLATFORM_OS.items():
        prefix = f"qa-modular-package-{platform}-"
        if artifact_name.startswith(prefix):
            remainder = artifact_name[len(prefix):]
            key, _, suffix = remainder.partition("-")
            if not key:
                return None
            if key and suffix and f"-{suffix}" in MODULE_SUFFIXES:
                template = MODULE_SUFFIXES[f"-{suffix}"]
            else:
                template = MODULE_SUFFIXES[""]
            return template.format(os=os_name) + " / "
    if artifact_name.startswith("runtime-native-build-"):
        platform = artifact_name.split("-")[3]
        if platform in {"linux", "windows", "macos"}:
            return f"build-{platform} / "
    return None


def classify(artifact_name: str, artifacts: list[tuple[str, bool]], jobs: list[tuple[str, str, str]]) -> str:
    """Return 'ready', 'wait', or a failure reason from one API snapshot."""
    for name, expired in artifacts:
        if name == artifact_name and not expired:
            return "ready"
    producer = producing_job_prefix(artifact_name)
    failed_conclusions = {"failure", "cancelled", "timed_out", "startup_failure", "action_required"}
    if producer:
        matching = [job for job in jobs if job[0].startswith(producer)]
        for _, status, conclusion in matching:
            if status == "completed" and conclusion in failed_conclusions:
                return f"producer job {producer!r} ended with {conclusion} before producing {artifact_name}"
        if matching and all(status == "completed" for _, status, _ in matching):
            return f"producer job {producer!r} completed without producing {artifact_name}"
    elif jobs and all(status == "completed" for _, status, _ in jobs):
        return f"workflow run completed without producing {artifact_name}"
    return "wait"


class GitHubReader:
    """Read run artifacts/jobs with ETag caching; 304 responses do not bill rate limits."""

    def __init__(self, repo: str, run_id: str, env: dict[str, str]):
        self.repo = repo
        self.run_id = run_id
        self.env = env
        self.etags: dict[str, str] = {}
        self._last_values: dict[str, dict] = {}

    def _get(self, resource: str) -> dict:
        command = ["gh", "api", "--include", resource]
        etag = self.etags.get(resource)
        if etag:
            command.extend(["--header", f"If-None-Match: {etag}"])
        result = subprocess.run(command, env=self.env, capture_output=True, check=True)
        header, _, body = result.stdout.partition(b"\r\n\r\n")
        if not body:
            header, _, body = result.stdout.partition(b"\n\n")
        status = header.splitlines()[0].split() if header else [b""]
        if etag and len(status) > 1 and status[1] == b"304":
            return json.loads(json.dumps({"__cached__": True}))
        value = json.loads(body.decode("utf-8-sig"))
        for line in header.splitlines():
            name, _, value_text = line.partition(b":")
            if name.lower() == b"etag":
                self.etags[resource] = value_text.strip().decode("ascii")
                break
        return value

    def _paginated(self, resource: str, key: str) -> list[dict]:
        items: list[dict] = []
        page = 1
        while True:
            path = f"repos/{self.repo}/actions/runs/{self.run_id}/{resource}?per_page=100&page={page}"
            value = self._get(path)
            if value == {"__cached__": True}:
                value = self._last_values.get(path, {})
            else:
                self._last_values[path] = value
            batch = value.get(key, [])
            items.extend(batch)
            if len(batch) < 100:
                return items
            page += 1

    def state(self) -> tuple[list[tuple[str, bool]], list[tuple[str, str, str]]]:
        artifacts = [(str(item.get("name", "")), bool(item.get("expired")))
                     for item in self._paginated("artifacts", "artifacts")]
        jobs = [(str(item.get("name", "")), str(item.get("status", "")), str(item.get("conclusion") or ""))
                for item in self._paginated("jobs", "jobs")]
        return artifacts, jobs


def wait_and_download(name: str, path: str, *, timeout: float, poll: float,
                      env: dict[str, str] | None = None) -> int:
    env = dict(os.environ if env is None else env)
    repo = env["GITHUB_REPOSITORY"]
    run_id = env["GITHUB_RUN_ID"]
    reader = GitHubReader(repo, run_id, env)
    deadline = time.monotonic() + timeout
    while True:
        artifacts, jobs = reader.state()
        state = classify(name, artifacts, jobs)
        if state == "ready":
            os.makedirs(path, exist_ok=True)
            subprocess.run(["gh", "run", "download", run_id, "--repo", repo,
                            "--name", name, "--dir", path], env=env, check=True)
            print(f"Downloaded {name} into {path}", flush=True)
            return 0
        if state != "wait":
            print(f"qa-wait-artifact: {state}", file=sys.stderr, flush=True)
            return 1
        if time.monotonic() >= deadline:
            print(f"qa-wait-artifact: timed out after {int(timeout)}s waiting for {name}",
                  file=sys.stderr, flush=True)
            return 1
        time.sleep(poll)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", default=os.environ.get("QA_ARTIFACT_NAME", ""))
    parser.add_argument("--path", default=os.environ.get("QA_ARTIFACT_PATH", ""))
    parser.add_argument("--timeout-seconds", type=float,
                        default=float(os.environ.get("QA_ARTIFACT_TIMEOUT", "3600")))
    parser.add_argument("--poll-seconds", type=float,
                        default=float(os.environ.get("QA_ARTIFACT_POLL", "30")))
    args = parser.parse_args(argv)
    if not args.name or not args.path:
        parser.error("--name and --path are required")
    return wait_and_download(args.name, args.path, timeout=args.timeout_seconds,
                             poll=args.poll_seconds)


if __name__ == "__main__":
    raise SystemExit(main())
