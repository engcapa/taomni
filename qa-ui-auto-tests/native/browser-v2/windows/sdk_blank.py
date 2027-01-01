"""Offline Windows SDK blank-page diagnostic. Never qualifies a signed candidate.

Build from the original pinned minimal distribution only. There is no input
for an executable, an existing candidate, a certificate, a URL or a probe mode.
The controller never grants document access. The network check closes
itself after five local resolver responses. Other controls stop at blank.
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
    NO_WINDOW,
    COMPARISON, PROJECT, QA_IMAGES, VENDOR, VERSION, WINDOWS_SDK, WORK, check_tree,
    compile_client, extract, file_digest, require, source_files, stage_payload,
)
from package_qa import (
    VERSION as PACKAGE_VERSION, disposable_root, guarded_cleanup, installer,
    make_package, verify_installed_bytes,
)
from runtime_tree import copy_runtime, inventory
from probe_modes import BLANK_STARTUP, NETWORK_CHECKS, SDK_CONTAINER, SDK_OFFSCREEN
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
                                   env={**os.environ, "TAOMNI_SDK_BLANK_IMAGES": str(runtime)},
                                   timeout=120, creationflags=NO_WINDOW)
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


def installation_comparison(package, runtime: Path, entries: dict) -> dict:
    """One externally approved, original 158 SDK copy. Never an installed version."""
    from candidate import EXE
    from installation_copy import PUBLIC_NAMES, check_permissions, public_files
    from loader_install import INSTALL_SID, compare_readers
    from network_sandbox import current_user_sid, validate_runtime
    from sandbox_access import ENGINE_FILES

    validate_runtime(runtime)
    require(package.proof.get("purpose") == "sdk-blank-only"
            and package.proof.get("releaseEligible") is False
            and package.proof.get("cef") == VERSION and "signing" not in package.proof,
            "only the original CEF 158 SDK comparison is supported")
    require(runtime.parent == package.directory.parents[1] / "runtime"
            and runtime.name.startswith(PACKAGE_VERSION + "-" + package.digest[:16] + "-")
            and entries == inventory(package), "incorrect SDK comparison copy")
    files = public_files(package)
    check_permissions(runtime, files, applied=False)
    require(original_images(runtime) == package.proof["originalImages"], "changed original SDK")
    check_tree(runtime, entries)
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    subprocess.run([str(tool), str(runtime), "/grant", f"*{INSTALL_SID}:(OI)(CI)(RX)",
                    f"*{current_user_sid()}:(OI)(CI)(RX)"], check=True, capture_output=True, timeout=60,
                   creationflags=NO_WINDOW)
    check_permissions(runtime, files, applied=True)
    readers = compare_readers(runtime, control=False)
    expected = {name: True for name in (".", *ENGINE_FILES)}
    require(readers == {"normal": expected, "low": expected}, "SDK code unavailable")
    return {"publicNamesSha256": PUBLIC_NAMES, "verifiedFiles": len(files),
            "capability": "lpacChromeInstallFiles", "readerRx": readers}


def observe(package, output: Path, sources, *, installation_rx: bool, mode: str) -> Path:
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
    with engine_receipt(evidence, mode, package.digest, sources) as record:
        record.update({"purpose": "sdk-blank-only", "releaseEligible": False, "cef": package.proof["cef"]})
        record["originalImages"] = original_images(runtime)
        if installation_rx:
            from candidate import EXE
            from installation_copy import check_permissions, public_files
            from network_sandbox import network_sid

            sources.recheck()
            record["installationAccess"] = installation_comparison(package, runtime, entries)
            record["expectedNetworkSid"] = network_sid(runtime / EXE)
        else:
            sid = record["expectedNetworkSid"] = authorize_runtime(runtime)
            access = record["networkCodeAccess"] = observed_access(runtime, sid)
            require(all(all(entry.values()) for entry in access.values()), "missing network code RX")
        seed_profile(cwd)
        if mode in BLANK_STARTUP:
            from network_directory import check_directory, prepare_directory
            prepare_directory(cwd, runtime)
        check_tree(runtime, entries)

        def collect():
            copy_logs(cwd, runtime, evidence, package.root)
            record["networkProfile"] = profile_observation(cwd, runtime)
            if mode in BLANK_STARTUP:
                check_directory(cwd, runtime)
                record["startupDirectoryIntact"] = True
            if installation_rx:
                check_permissions(runtime, public_files(package), applied=True)
                if mode in NETWORK_CHECKS:
                    names = {entry.name for entry in runtime.iterdir() if entry.name not in entries}
                    extra = names - {"locales"}
                    if extra:
                        known = {"Dictionaries", "GPUCache", "Crashpad", "ShaderCache", "DawnCache",
                                 "DawnGraphiteCache", "DawnWebGPUCache", "BrowserMetrics", "User Data"}
                        record["unexpectedRuntimeEntries"] = sorted(extra & known)
                        record["unclassifiedRuntimeEntries"] = len(extra - known)
                check_tree(runtime, entries)
                record["installationCopyIntact"] = True

        with guarded_cleanup("SDK observation and log collection", collect):
            run_control(runtime, evidence, cwd, record, sources)
        require(not record["remainingBeforeCleanup"] and not record["remainingAfterCleanup"],
                "unexpected surviving process")
        terminal = "normal-exit" if mode in NETWORK_CHECKS else "denied-before-fixture"
        require(record["events"][-1]["event"] == terminal, "unexpected SDK shutdown")
        if mode in NETWORK_CHECKS:
            from network_stability import check_complete
            check_complete(record)
        else:
            check_history(record)
        profile = record["networkProfile"]
        require(profile["requested"] and not profile.get("failedLaunchVersion")
                and profile["defaultCreated"] and not profile["stateBesideExecutable"], "invalid profile")
        check_tree(runtime, entries)
        verify_installed_bytes(package)
        record.update({"phase": "sdk-blank-only", "passed": True})
    return runtime


def observe_serial(package, output: Path, sources, mode: str) -> None:
    """One installation, three cold launches. Destroy each RX copy before the next."""
    base = package.directory.parents[1] / "runtime"
    sids = set()
    for index in range(1, 4):
        folder = output / f"cold-{index:02}"
        folder.mkdir()
        require(not base.exists() or not any(base.iterdir()), "previous runtime still present")
        sources.recheck()
        runtime = observe(package, folder, sources, installation_rx=True, mode=mode)
        record = json.loads((folder / "sdk-observation/engine.json").read_text("utf-8"))
        sid = record["expectedNetworkSid"]
        require(record["passed"] is True and record["archiveSha256"] == package.digest
                and record["appContainerLifecycle"]["restored"] is True
                and record["installationCopyIntact"] is True and not record["remainingAfterCleanup"]
                and sid and sid not in sids, "previous cold start incomplete or reused a container")
        sids.add(sid)
        require(runtime.parent == base and base.is_relative_to(package.root)
                and runtime.resolve(strict=True) == runtime
                and runtime.name.startswith(PACKAGE_VERSION + "-" + package.digest[:16] + "-")
                and list(base.iterdir()) == [runtime], "unexpected SDK runtime location")
        check_tree(runtime, inventory(package))
        shutil.rmtree(runtime)
        require(not os.path.lexists(runtime), "previous runtime still present")
    sources.recheck()


def run(cache: Path, version: str, *, installation_rx: bool = False,
        mode: str = "deny", approved_empty_dirs: bool = False,
        serial_rx: bool = False) -> None:
    require(not serial_rx or (not installation_rx and mode in {SDK_CONTAINER, *SDK_OFFSCREEN}),
            "serial approval is only for three independent AppContainer checks")
    installation_rx = installation_rx or serial_rx
    require(not installation_rx or version == VERSION, "installation comparison requires CEF 158")
    require(mode in {"deny", "registered-deny", *NETWORK_CHECKS, *BLANK_STARTUP}, "unsupported SDK control")
    require(mode == "deny" or installation_rx, "comparison requires a single approved installation copy")
    require((mode in BLANK_STARTUP) == approved_empty_dirs,
            "separate approval required for the two empty startup directories")
    WORK.mkdir(exist_ok=True, parents=True)
    require(WORK.resolve() == WORK, "linked QA root")
    output = WORK / ("sdk-blank-" + secrets.token_hex(8))
    output.mkdir()
    print(output, flush=True)
    record = build(cache, output, version)
    sources = compare_sources(output, file_digest(output / "build.json"))
    sources.recheck()
    cleanup = {"installationRx": installation_rx, "removed": False, "cleaned": False}
    root = None
    try:
        with disposable_root() as root:
            package = make_package(output, record, root)
            cleanup["archiveSha256"] = package.digest
            installer(package, output)

            def uninstall():
                installer(package, output, remove=True)
                cleanup["removed"] = True

            with guarded_cleanup("SDK observation and uninstall", uninstall):
                if serial_rx:
                    observe_serial(package, output, sources, mode)
                else:
                    observe(package, output, sources, installation_rx=installation_rx, mode=mode)
    finally:
        cleanup["cleaned"] = root is not None and not os.path.lexists(root)
        (output / "cleanup.json").write_text(json.dumps(cleanup, indent=2), "utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--cef", choices=["158", "156"], required=True)
    parser.add_argument("--approved-serial-installation-rx", action="store_true",
                        help="Requires explicit approval for three successive disposable CEF 158 copies")
    parser.add_argument("--approved-single-copy-installation-rx", action="store_true",
                        help="Requires separate operator approval for one disposable CEF 158 copy")
    parser.add_argument("--comparison", choices=["deny", "registered-deny", *sorted(NETWORK_CHECKS | BLANK_STARTUP)],
                        default="deny", help="Always stops before fixture release")
    parser.add_argument("--approved-empty-startup-rx", action="store_true",
                        help="Requires separate approval for per-run SID RX on two empty directories")
    args = parser.parse_args()
    run(args.cache.resolve(strict=True), VERSION if args.cef == "158" else COMPARISON,
        installation_rx=args.approved_single_copy_installation_rx, mode=args.comparison,
        approved_empty_dirs=args.approved_empty_startup_rx, serial_rx=args.approved_serial_installation_rx)
