"""Pin the unsigned ARM64 build batch and verify each module before its signer starts."""
from __future__ import annotations

import filecmp
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys

from .ci_lanes import macos_batch
from .module_qa_versions import lifecycle_versions


def verify_plan(plan, batch, *, sha, key, run, attempt, runner):
    if (plan["run_id"], plan["attempt"], plan["macos_runner"]) != (run, attempt, runner):
        raise ValueError("ARM64 batch run, attempt or runner differs from selection")
    if not batch or batch != macos_batch(plan, key, sha):
        raise ValueError("ARM64 host recipes differ from the selected builds")


def verify_binary(path):
    # Rust produces thin little-endian Mach-O arm64 executables. Verify the
    # same header on macOS and after the unprivileged Linux download.
    if not path.is_file() or path.is_symlink():
        raise ValueError(f"missing regular host: {path}")
    with path.open("rb") as stream:
        header = stream.read(32)
    if len(header) != 32 or struct.unpack_from("<II", header) != (0xFEEDFACF, 0x0100000C):
        raise ValueError(f"expected a Darwin ARM64 binary: {path}")
    if struct.unpack_from("<I", header, 12)[0] != 2:
        raise ValueError(f"expected a Mach-O executable: {path}")


def verify_host(root, slug, sha, recipe):
    if (recipe["platform"], recipe["target"]) != ("darwin-aarch64", "aarch64-apple-darwin"):
        raise ValueError("unexpected ARM64 host target")
    source = json.loads((root / "candidate-source.json").read_bytes())
    if source != dict(module=slug, platform=recipe["platform"], sourceSha=sha):
        raise ValueError("candidate module/source/platform differs")
    expected = {"unsigned-module": slug}
    if recipe["legacy_roster"]:
        if slug != "hello-plugin":
            raise ValueError("unexpected legacy roster")
        expected["unsigned-roster-mfa"] = "mfa"
    if recipe["lifecycle"]:
        expected["unsigned-previous"] = slug
    for folder in ("unsigned-module", "unsigned-previous", "unsigned-roster-mfa"):
        path = root / folder
        if folder not in expected:
            if path.exists():
                raise ValueError(f"unexpected candidate variant: {folder}")
            continue
        module = expected[folder]
        manifest = json.loads((Path("src-tauri/plugins") / module / "module.json").read_bytes())
        if folder == "unsigned-previous":
            manifest["version"], _ = lifecycle_versions(module, manifest["version"])
        if json.loads((path / "module.json").read_bytes()) != manifest:
            raise ValueError(f"wrong module manifest: {folder}")
        host = manifest["entry"]["host"]
        verify_binary(path / host)
        if folder == "unsigned-previous" and filecmp.cmp(path / host, root / "unsigned-module" / host, shallow=False):
            raise ValueError(f"previous {slug} host must be independently compiled")


def main():
    if sys.argv[1:] == ["verify-plan"]:
        env = os.environ
        sha = env["GITHUB_SHA"]
        if (subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != sha
                or platform.system() != "Darwin" or platform.machine().lower() != "arm64"):
            raise ValueError("expected the pinned checkout on a native ARM64 Mac")
        plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
        verify_plan(plan, json.loads(env["QA_HOSTS"]), sha=sha, key=env["QA_ARTIFACT_KEY"],
                    run=env["GITHUB_RUN_ID"], attempt=env["GITHUB_RUN_ATTEMPT"],
                    runner=env["QA_MACOS_RUNNER"])
    elif len(sys.argv) == 3 and sys.argv[1] == "check":
        verify_host(Path(sys.argv[2]), os.environ["QA_MODULE"], os.environ["MODULE_SOURCE_SHA"],
                    json.loads(os.environ["QA_HOST_RECIPE"]))
    else:
        raise SystemExit("expected verify-plan or check PATH")


if __name__ == "__main__":
    main()
