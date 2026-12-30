"""Offline replacement of both Linux entry binaries. No CEF process is started."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import tempfile

from build_candidate import Candidate, summary
from distribution import canonical, digest, index_hash, regular, require, verify_tree
import installer_binary
import installer_inputs
from probe import now, source_digests
from runtime_image import EXECUTABLES, check_root, inspect_runtime
from runtime_tree import check_files, publish_active, runtime_parent, stage_payload
from signed_package import (
    NEXT, PREVIOUS, REVIEWED, ROOT, VERSION, Package, Signer, archive_predecessor, check_install,
    check_version, installer, private_directory, reviewed_candidate, write_archive,
)


OLD_ARCHIVE = "61e92c3332b6dfb4f1a8338bd9b62e8e7c364d6faf9acb6f6039096cc921892d"
NEW_ARCHIVE = "d010ee3f959761746b680e5ca853358c2e9ff8d67974c065d8a8b525e57be359"
STAGES = ("initial", "replacement", "rollback")
SCHEMA = "linux-cef-qa-replacement-v1"


def changed_files(old: dict, new: dict) -> list[str]:
    require(len(old) == 234 and old.keys() == new.keys(), "different runtime layout")
    changes = sorted(name for name in old if old[name] != new[name])
    require(changes == sorted(EXECUTABLES)
            and all(old[name]["sha256"] != new[name]["sha256"] for name in changes),
            "expected both QA entry images and no vendor changes")
    return changes


def predecessor(cache: Path, current: Candidate) -> Candidate:
    """Only this previously reviewed inventory can seed an installation."""
    root = cache.absolute() / ("candidate-" + PREVIOUS[:20])
    check_root(root, executable=True)
    check_root(root / "runtime", executable=True)
    path = root / "qa-inventory.json"
    require(regular(path).st_size <= 1024**2 and digest(path) == PREVIOUS, "wrong historical inventory")
    record = json.loads(path.read_bytes())
    require(index_hash(record) == PREVIOUS and path.read_bytes() == canonical(record)
            and index_hash(current.record) == REVIEWED, "not the selected inventory pair")
    require(record.keys() == current.record.keys() and all(
        value == current.record[name] for name, value in record.items()
        if name not in ("files", "sources")), "different SDK, toolchain or ABI")
    old = Candidate(root, record)
    changed_files(old.files, current.files)
    verify_tree(old.runtime, old.files)
    require(inspect_runtime(old.runtime) == old.record["images"], "historical image mismatch")
    return old


def archives(root: Path, old: Candidate, current: Candidate) -> Package:
    signer = Signer()
    base = archive_predecessor(old, root, signer)
    update = write_archive(current, root, signer, NEXT)
    require(base["sha256"] == OLD_ARCHIVE and update["sha256"] == NEW_ARCHIVE,
            "unexpected signed replacement pair")
    return Package(root, old, signer.public, base, update)


def pointer(package: Package, current: Candidate, stage: str) -> str:
    require(stage in STAGES, "unexpected activation stage")
    if stage != "replacement":
        return check_install(package, updated=stage == "rollback")
    path = package.module / "active.json"
    require(regular(path).st_size < 1024**2, "oversized active pointer")
    stamp = digest(path)
    active = json.loads(path.read_bytes())
    require(active.get("activeVersion") == NEXT and active.get("previousVersion") == VERSION,
            "replacement is not active")
    check_version(package.module, current, package.update)
    require(digest(path) == stamp, "replacement changed during verification")
    return stamp


def sentinel(package: Package, expected=None):
    path = package.module / "data/sentinel"
    info = regular(path)
    require(path.resolve() == path and info.st_size == 4 and path.read_bytes() == b"keep",
            "retained data changed")
    require(expected is None or os.path.samestat(info, expected), "retained file replaced")
    return info


def activation(package: Package, current: Candidate, stage: str, marker, report: dict):
    """Make an executable tree from the verified installation. Inspect it without launch."""
    candidate, archive = ((current, package.update) if stage == "replacement"
                          else (package.candidate, package.base))
    stamp = pointer(package, current, stage)
    parent = runtime_parent(package)
    target = parent / ("linux-" + archive["sha256"][:20])
    with tempfile.TemporaryDirectory(dir=parent, prefix=".incoming-") as temp:
        temporary = Path(temp)
        stage_payload(package.module / "versions" / archive["version"], candidate, temporary)
        check_files(temporary, candidate)
        publish_active(package, stamp, temporary, target)
    try:
        check_files(target, candidate)
        require(digest(package.module / "active.json") == stamp, "activation changed during copy")
        sentinel(package, marker)
        report["active"].append({
            "stage": stage, "version": archive["version"], "activationSha256": stamp,
            "archive": archive["sha256"], "inventory": index_hash(candidate.record),
            "entries": {name: digest(target / name) for name in EXECUTABLES},
            "runtime": target.name, "retained": True,
        })
    finally:
        require(target.resolve() == target and shutil.rmtree.avoids_symlink_attacks, "unsafe cleanup")
        shutil.rmtree(target)
    require(not os.path.lexists(target), "retired runtime remains")
    return stamp


def replace(package: Package, old_stamp: str, output: Path, runner, report: dict):
    """A fully copied, valid but superseded tree must not be published."""
    parent = runtime_parent(package)
    target = parent / ("linux-" + package.base["sha256"][:20])
    with tempfile.TemporaryDirectory(dir=parent, prefix=".old-") as temp:
        old = Path(temp)
        stage_payload(package.installed, package.candidate, old)
        check_files(old, package.candidate)
        require(digest(package.module / "active.json") == old_stamp, "initial pointer changed")
        report["replace"] = installer(package, output, "replace", runner)
        changed = digest(package.module / "active.json")
        require(changed != old_stamp, "replacement did not change the pointer")
        try:
            publish_active(package, old_stamp, old, target)
        except ValueError as error:
            require(str(error) == "stale active version", "wrong stale refusal")
        else:
            raise ValueError("stale tree was published")
        require(not os.path.lexists(target) and digest(package.module / "active.json") == changed,
                "stale publication changed current runtime")
        report["staleRejected"] = True


def exercise(package: Package, current: Candidate, output: Path, runner, report: dict):
    report["stage"] = "install"
    report["install"] = installer(package, output, "install", runner)
    marker = sentinel(package)
    old = activation(package, current, "initial", marker, report)
    report["stage"] = "replace"
    print("Activating the signed replacement and refusing an old staged copy", flush=True)
    replace(package, old, output, runner, report)
    activation(package, current, "replacement", marker, report)
    report["stage"] = "restore"
    print("Reopening both proofs and rolling back in a fresh process", flush=True)
    report["restore"] = installer(package, output, "restore", runner)
    activation(package, current, "rollback", marker, report)
    report["stage"] = "remove"
    report["remove"] = installer(package, output, "remove", runner)
    sentinel(package, marker)
    require(not any(os.path.lexists(package.module / n) for n in ("versions", "runtime")),
            "replacement trees remain")
    report["retained"] = True


def run(cache: Path, output: Path):
    output = output.absolute()
    require(output.resolve() == output and not os.path.lexists(output), "use a fresh report")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    report = dict(schema=SCHEMA, stage="compile", started=now(), platform=platform.machine(),
                  sources=source_digests(), active=[], launched=False, sandboxGatePassed=False)
    root = None
    try:
        print("Preparing the isolated Linux installer", flush=True)
        runner, report["installer"] = installer_binary.build(ROOT / "src-tauri", output)
        report["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, report["sources"])
        require(source_digests() == report["sources"], "sources changed during compilation")
        report["stage"] = "package"
        current = reviewed_candidate(cache)
        old = predecessor(cache, current)
        report.update(original=summary(old), replacement=summary(current),
                      changes=changed_files(old.files, current.files))
        print("Preparing two different pinned archives with one disposable key", flush=True)
        with private_directory(max(report[key]["bytes"] for key in ("original", "replacement"))) as root:
            package = archives(root, old, current)
            report.update(base=package.base, update=package.update,
                          qaPublicKeySha256=hashlib.sha256(package.public.encode()).hexdigest())
            exercise(package, current, output, runner, report)
        require(source_digests() == report["sources"], "source set changed")
        report["stage"] = "complete"
    finally:
        report.update(finished=now(), cleanup=root is not None and not os.path.lexists(root))
        with (output / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True)
    require(report["cleanup"], "temporary root not removed")
    print("Linux QA replacement and rollback complete", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    run(args.cache, args.output)
