"""Read original runner archives, preserving the bytes bound by each receipt."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
import zipfile

from ci_live_shards import GitHubArtifacts, expected_entries
from qa_ui_auto.console_process import console_kwargs


def restore(source, target):
    target.mkdir(parents=True, exist_ok=True)
    for artifact in source.iterdir():
        if artifact.name.startswith('qa-selection-'):
            shutil.copy2(artifact / 'selection.json', target / 'selection.json')
        elif artifact.name.startswith('qa-'):
            entry = artifact.name.removeprefix('qa-').rsplit('-', 1)[0]
            shutil.copytree(artifact, target / entry, dirs_exist_ok=True)
    if not (target / 'selection.json').is_file():
        raise SystemExit('Selection artifact missing: planning failed; no execution claimed')


def check_attachments(archive: zipfile.ZipFile, target: Path) -> None:
    """Check the signed inventory against the verified ZIP without unpacking user data."""
    members = {member.filename: member for member in archive.infolist()}
    if len(members) != len(archive.infolist()):
        raise ValueError("duplicate attachment in the original archive")
    for receipt in target.glob("run-*/runner_receipt.json"):
        inventory = json.loads(receipt.read_bytes())["artifacts"]
        seen = set()
        for binding in inventory:
            # Runner-owned Windows paths use backslashes. The ZIP uses slashes.
            path = binding["path"]
            if not isinstance(path, str):
                raise ValueError("invalid receipt path")
            name = f"{receipt.parent.name}/{path}"
            if name not in members:
                name = name.replace("\\", "/")
            item = members.get(name)
            if (name in seen or not item or item.is_dir() or type(binding["bytes"]) is not int
                    or binding["bytes"] != item.file_size
                    or not re.fullmatch(r"sha256:[0-9a-f]{64}", binding["sha256"])):
                raise ValueError("incomplete receipt attachment")
            with archive.open(item) as stream:
                if "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest() != binding["sha256"]:
                    raise ValueError("receipt attachment content differs")
            seen.add(name)


def extract(path, digest, target, kind):
    """Verify the full ZIP before selecting the unmodified aggregate inputs."""
    with path.open("rb") as stream:
        if "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError("artifact SHA-256 mismatch")
    patterns = {
        "selection": r"selection\.json",
        "frontend": r"vitest-(receipt|execution)\.json",
        "entry": r"(ci-outcome|build-identity)\.json|run-[a-zA-Z0-9_-]+/(summary|runner_receipt)\.json",
    }
    with zipfile.ZipFile(path) as archive:
        seen = set()
        for member in archive.infolist():
            name = member.filename
            if not re.fullmatch(patterns[kind], name):
                if kind == "entry" and name.endswith(("/summary.json", "/runner_receipt.json")):
                    raise ValueError("unexpected nested evidence path")
                continue
            if name in seen:
                raise ValueError(f"duplicate evidence: {name}")
            seen.add(name)
            output = target / name
            output.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(member) as src, output.open("xb") as dst:
                shutil.copyfileobj(src, dst)
        if kind == "entry":
            try:
                check_attachments(archive, target)
            except (ValueError, KeyError, TypeError) as exc:
                # Let the aggregate retain every available case result and
                # report this infrastructure error alongside missing shards.
                (target / "archive-error.txt").write_text(
                    f"Incomplete or invalid receipt attachments in the original ZIP ({type(exc).__name__})\n",
                    encoding="utf-8",
                )


def download(client, candidates, target, kind):
    if len(candidates) != 1:
        raise ValueError(f"expected one current {kind} artifact, found {len(candidates)}")
    artifact, = candidates
    owner = artifact.get("workflow_run") or {}
    # The workflow revision may intentionally test a different checkout.
    # Bind the GitHub object to its producer and the plan to the tested SHA.
    if (str(owner.get("id")) != client.run_id or owner.get("head_sha") != os.environ["GITHUB_SHA"]
            or type(artifact.get("size_in_bytes")) is not int or artifact["size_in_bytes"] <= 0
            or not re.fullmatch(r"sha256:[0-9a-f]{64}", artifact.get("digest") or "")):
        raise ValueError("unexpected archive producer, size or digest metadata")
    for attempt in range(3):
        try:
            with TemporaryDirectory(dir=target.parent) as temp:
                path = Path(temp) / "original.zip"
                stage = Path(temp) / "evidence"
                stage.mkdir()
                endpoint = f"repos/{client.repository}/actions/artifacts/{int(artifact['id'])}/zip"
                with path.open("wb") as stream:
                    subprocess.run(["gh", "api", endpoint], stdout=stream, timeout=180, check=True,
                                   **console_kwargs())
                if path.stat().st_size != artifact["size_in_bytes"]:
                    raise ValueError("original archive size differs from GitHub")
                extract(path, artifact["digest"], stage, kind)
                if kind == "selection":
                    plan = json.loads((stage / "selection.json").read_bytes())
                    if (plan["run_id"] != client.run_id or plan["attempt"] != os.environ["GITHUB_RUN_ATTEMPT"]
                            or plan["head"] != os.environ["QA_HEAD"]):
                        raise ValueError("selection differs from the requested invocation")
                    expected_entries(plan)
                    (stage / "selection.json").replace(target / "selection.json")
                else:
                    stage.rename(target)
                print(f"Verified {artifact['name']} ({path.stat().st_size} bytes)", flush=True)
                return
        except (OSError, ValueError, subprocess.SubprocessError, zipfile.BadZipFile) as exc:
            if attempt == 2:
                raise
            print(f"Retrying {artifact['name']}: {type(exc).__name__}", flush=True)
            time.sleep(3 * (attempt + 1))


def collect(target, key):
    client = GitHubArtifacts(os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_RUN_ID"])
    target.mkdir(exist_ok=True, parents=True)
    for attempt in range(3):
        try:
            listing = client.listing("artifacts")
            break
        except (OSError, ValueError, subprocess.SubprocessError):
            if attempt == 2:
                raise
            time.sleep(5)
    artifacts = {}
    for item in listing:
        if item.get("expired") is False:
            artifacts.setdefault(item["name"], []).append(item)
    download(client, artifacts.get(f"qa-selection-{key}", []), target, "selection")
    plan = json.loads((target / "selection.json").read_bytes())
    requests = {entry: "entry" for entry in expected_entries(plan)}
    requests.update({f"frontend-unit-shard-{n}": "frontend" for n in range(1, 5)})
    # Absent shards remain absent. The strict report enumerates all their IDs.
    with ThreadPoolExecutor(max_workers=4) as pool:
        pending = {entry: pool.submit(download, client, artifacts[name], target / entry, kind)
                   for entry, kind in requests.items()
                   if (name := f"qa-{entry}-{key}") in artifacts}
        failed = []
        for entry, future in pending.items():
            try:
                future.result()
            except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, zipfile.BadZipFile) as exc:
                # Preserve every healthy shard for the report step. Nothing
                # from an unverified archive can contribute case results.
                failed.append(entry)
                directory = target / entry
                directory.mkdir(exist_ok=True)
                message = f"Could not collect original ZIP for {entry} ({type(exc).__name__})"
                (directory / "archive-error.txt").write_text(message + "\n", encoding="utf-8")
                print(message, file=sys.stderr)
        if failed:
            raise RuntimeError("Failed QA artifact checks: " + ", ".join(failed))


if __name__ == "__main__":
    if sys.argv[1] == "--github":
        collect(Path(sys.argv[2]), os.environ["QA_ARTIFACT_KEY"])
    else:
        restore(*map(Path, sys.argv[1:]))
