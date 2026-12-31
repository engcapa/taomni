"""Offline Windows SDK blank-page diagnostic. Never qualifies a signed candidate.

Build from the original pinned minimal distribution only. There is no input
for an executable, an existing candidate, a certificate, a URL or a probe mode.
The controller terminates the Job before granting document access.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile

from candidate import (
    COMPARISON, PROJECT, QA_IMAGES, VENDOR, VERSION, WINDOWS_SDK, WORK, check_tree,
    compile_client, extract, file_digest, require, source_files, stage_payload,
)
from package_qa import (
    VERSION as PACKAGE_VERSION, disposable_root, guarded_cleanup, installer,
    make_package, verify_installed_bytes,
)
from runtime_tree import copy_runtime, inventory
from source_evidence import SOURCE_TYPES, compare_sources


def check_images(images: dict) -> None:
    require(images == {**dict.fromkeys(QA_IMAGES, "NotSigned"), VENDOR: "Microsoft"},
            "unexpected original SDK or application signer")


def original_images(runtime: Path) -> dict:
    powershell = Path(os.environ["ProgramFiles"]) / "PowerShell/7/pwsh.exe"
    command = r"""
$ErrorActionPreference = "Stop"
$result = @{}
foreach ($file in Get-ChildItem -LiteralPath $env:TAOMNI_SDK_BLANK_IMAGES -File) {
    if ($file.Extension -notin '.exe','.dll') { continue }
    $sig = Get-AuthenticodeSignature -LiteralPath $file.FullName
    if ($sig.Status -eq 'Valid' -and $sig.SignerCertificate.Subject -match 'O=Microsoft Corporation,') {
        $result[$file.Name] = 'Microsoft'
    } else { $result[$file.Name] = [string]$sig.Status }
}
$result | ConvertTo-Json -Compress
"""
    data = subprocess.check_output([str(powershell), "-NoProfile", "-NonInteractive", "-Command", command],
                                   env={**os.environ, "TAOMNI_SDK_BLANK_IMAGES": str(runtime)}, timeout=120)
    images = json.loads(data)
    check_images(images)
    return images


def build(cache: Path, output: Path, version: str) -> dict:
    runtime = output / "payload/runtime"
    runtime.parent.mkdir()
    sources = {p.name: file_digest(p) for p in source_files(PROJECT)
               if p.is_file() and p.suffix in SOURCE_TYPES}
    with tempfile.TemporaryDirectory(dir=output, prefix="compile-") as tmp:
        work = Path(tmp)
        sdk = work / "sdk"
        kit, original = extract(cache, sdk, runtime, version=version)
        try:
            client, host = compile_client(sdk, work / "build")
        finally:
            if (work / "compile.log").is_file():
                shutil.copyfile(work / "compile.log", output / "compile.log")
        check_tree(sdk, kit)
        files = stage_payload(runtime, original, client, host)
    record = {
        "purpose": "sdk-blank-only", "releaseEligible": False,
        "platform": "windows-x86_64", "cef": version, "distributionSha256": WINDOWS_SDK[version].digest,
        "originalImages": original_images(runtime), "sources": sources,
        "inventory": {"runtime/" + k: v for k, v in files.items()},
    }
    (output / "build.json").write_text(json.dumps(record, indent=2, sort_keys=True), "utf-8")
    return record


def observe(package, output: Path, sources) -> None:
    from engine import (
        authorize_runtime, check_history, copy_logs, engine_receipt, observed_access,
        profile_observation, run_control, seed_profile,
    )

    verify_installed_bytes(package)
    entries = inventory(package)
    base = package.directory.parents[1] / "runtime"
    require(base.resolve() == base and base.is_relative_to(package.root), "redirected SDK root")
    base.mkdir(exist_ok=True)
    name = PACKAGE_VERSION + "-" + package.digest[:16] + "-" + secrets.token_hex(8)
    runtime = copy_runtime(package.directory / "runtime", base, name, entries)
    cwd = package.directory.parents[3] / ("run-" + secrets.token_hex(8))
    cwd.mkdir()
    evidence = output / "sdk-observation"
    with engine_receipt(evidence, "deny", package.digest, sources) as record:
        record.update({"purpose": "sdk-blank-only", "releaseEligible": False, "cef": package.proof["cef"]})
        record["originalImages"] = original_images(runtime)
        sid = record["expectedNetworkSid"] = authorize_runtime(runtime)
        access = record["networkCodeAccess"] = observed_access(runtime, sid)
        require(all(all(entry.values()) for entry in access.values()), "missing network code RX")
        seed_profile(cwd)
        check_tree(runtime, entries)

        def collect():
            copy_logs(cwd, runtime, evidence, package.root)
            record["networkProfile"] = profile_observation(cwd, runtime)

        with guarded_cleanup("SDK observation and log collection", collect):
            run_control(runtime, evidence, cwd, record, sources)
        require(not record["remainingBeforeCleanup"] and not record["remainingAfterCleanup"],
                "unexpected surviving process")
        require(record["events"][-1]["event"] == "denied-before-fixture", "unexpected document access")
        check_history(record)
        profile = record["networkProfile"]
        require(profile["requested"] and not profile.get("failedLaunchVersion")
                and profile["defaultCreated"] and not profile["stateBesideExecutable"], "invalid profile")
        check_tree(runtime, entries)
        verify_installed_bytes(package)
        record.update({"phase": "sdk-blank-only", "passed": True})


def run(cache: Path, version: str) -> None:
    WORK.mkdir(exist_ok=True, parents=True)
    require(WORK.resolve() == WORK, "linked QA root")
    output = WORK / ("sdk-blank-" + secrets.token_hex(8))
    output.mkdir()
    print(output, flush=True)
    record = build(cache, output, version)
    sources = compare_sources(output, file_digest(output / "build.json"))
    sources.recheck()
    with disposable_root() as root:
        package = make_package(output, record, root)
        installer(package, output)
        with guarded_cleanup("SDK observation and uninstall", lambda: installer(package, output, remove=True)):
            observe(package, output, sources)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--cef", choices=["158", "156"], required=True)
    args = parser.parse_args()
    run(args.cache.resolve(strict=True), VERSION if args.cef == "158" else COMPARISON)
