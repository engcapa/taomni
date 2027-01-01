"""Exercise signed, real-size inadmissible updates in one private Linux QA profile."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform

from distribution import digest, require
from fault_packages import FAULTS, signed_fault
from fault_records import SCHEMA, check_bytes, check_denial
import installer_binary
import installer_inputs
from probe import now, source_digests
from replace_runtime import sentinel
from runtime_image import check_root
from runtime_tree import materialized
from signed_package import (
    NEXT, PREFIX, REVIEWED, ROOT, VERSION, Package, Signer, check_install, check_version,
    installer, private_directory, reviewed_candidate, write_archive,
)


def attempt(package: Package, signer: Signer, case: str, output: Path, runner) -> dict:
    root = package.root
    check_root(root, executable=True)
    proof = signed_fault(package.candidate, root, signer, case)
    check_bytes(case, proof)
    expected = FAULTS[case].refusal
    args = {**os.environ, "TAOMNI_CEF_QA_RUN": root.name.removeprefix(PREFIX),
            "TAOMNI_CEF_QA_PUBLIC": package.public, "TAOMNI_CEF_QA_INVENTORY": REVIEWED,
            "TAOMNI_CEF_QA_REFUSAL": expected, "TAOMNI_CEF_QA_FAULT_SHA256": proof["sha256"]}
    log = output / (case + ".log")
    with log.open("xb") as stream:
        result = runner.execute("faults::reject_signed_update", root=ROOT / "src-tauri",
                                env=args, stream=stream)
    require(result.returncode == 0, "unexpected installer result")
    check_denial(log.read_text(encoding="utf-8"), proof["sha256"], expected)
    for name, sha in (("fault.taomni-plugin", proof["sha256"]),
                      ("fault.minisig", proof["envelopeSha256"])):
        path = root / name
        require(digest(path) == sha, "fault changed during inspection")
        path.unlink()
    return dict(proof, refusal=expected, logSha256=digest(log))


def exercise(package: Package, signer: Signer, output: Path, runner, report: dict):
    report["stage"] = "install"
    report["install"] = installer(package, output, "install", runner)
    marker = sentinel(package)
    before = check_install(package, updated=False)
    report["initialPointer"] = before
    try:
        for case in FAULTS:
            report["stage"] = case
            print("Checking signed refusal", case, flush=True)
            row = attempt(package, signer, case, output, runner)
            sentinel(package, marker)
            stamp = check_install(package, updated=False)
            require(before == stamp and not os.path.lexists(package.module / "versions" / NEXT)
                    and not os.path.lexists(package.module / "runtime"), "changed active installation")
            report["denials"].append(dict(row, pointer=stamp, retained=True))
        print("Retrying the same version with the healthy signed package", flush=True)
        report["stage"] = "update"
        report["updateResult"] = installer(package, output, "update", runner)
        sentinel(package, marker)
        report["restoredPointer"] = check_install(package, updated=True)
        require(report["restoredPointer"] != before, "missing rollback pointer change")
        check_version(package.module, package.candidate, package.update)
        with materialized(package, updated=True) as runtime:
            report["restoredRuntime"] = runtime.name
    finally:
        report["remove"] = installer(package, output, "remove", runner)
        sentinel(package, marker)
        require(not any(os.path.lexists(package.module / name) for name in ("versions", "runtime")),
                "incomplete removal")
        report["retained"] = True


def run(cache: Path, output: Path):
    output = output.absolute()
    require(output.resolve() == output and not os.path.lexists(output), "need a fresh report")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    report = dict(schema=SCHEMA, stage="compile", started=now(), platform=platform.machine(),
                  sources=source_digests(), launched=False, sandboxGatePassed=False, denials=[])
    root = None
    try:
        print("Compiling the isolated Linux QA installer", flush=True)
        runner, report["installer"] = installer_binary.build(ROOT / "src-tauri", output)
        report["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, report["sources"])
        require(source_digests() == report["sources"], "changed installer inputs")
        report["stage"] = "package"
        current = reviewed_candidate(cache)
        with private_directory(sum(row["bytes"] for row in current.files.values())) as root:
            signer = Signer()
            report.update(inventory=REVIEWED, qaPublicKeySha256=hashlib.sha256(signer.public.encode()).hexdigest(),
                          base=write_archive(current, root, signer, VERSION),
                          update=write_archive(current, root, signer, NEXT))
            package = Package(root, current, signer.public, report["base"], report["update"])
            exercise(package, signer, output, runner, report)
        require(source_digests() == report["sources"], "runner changed during installation")
        report["stage"] = "complete"
    finally:
        report.update(finished=now(), cleanup=root is not None and not os.path.lexists(root))
        with (output / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True)
    require(report["cleanup"], "temporary root not removed")
    print("Signed refusals and healthy retry complete", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    run(options.cache, options.output)
