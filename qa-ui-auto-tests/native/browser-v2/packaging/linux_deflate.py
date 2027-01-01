"""Linux 02A. Exercise the shared Rust ZIP writer without signing a release or running CEF."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import sys

import rust_handoff
from distribution import digest, require
import installer_binary
import installer_inputs
from probe import now, source_digests
from receipt_replay import Archive, check_installer, check_log, parse
from replace_runtime import sentinel
from runtime_image import EXECUTABLES, check_root
from runtime_tree import materialized
from signed_package import (
    NEXT, REVIEWED, ROOT, VERSION, check_install, check_version, installer, private_directory, reviewed_candidate,
)

SCHEMA = "linux-cef-qa-deflate-v1"


def lifecycle(package, output, runner, report):
    report["stage"] = "install"
    report["install"] = installer(package, output, "install", runner)
    marker = sentinel(package)
    try:
        before = check_install(package, updated=False)
        report["initialPointer"] = before
        report["stage"] = "upgrade"
        print("Verifying compressed upgrade and rollback", flush=True)
        report["upgrade"] = installer(package, output, "update", runner)
        sentinel(package, marker)
        pointer = check_install(package, updated=True)
        require(pointer != before, "no rollback record")
        report["restoredPointer"] = pointer
        check_version(package.module, package.candidate, package.update)
        with materialized(package, updated=True) as runtime:
            report["restoredRuntime"] = runtime.name
    finally:
        report["remove"] = installer(package, output, "remove", runner)
        sentinel(package, marker)
        require(not any(os.path.lexists(package.module / name) for name in ("versions", "runtime")),
                "uninstall left executable data")
        report["retained"] = True


def run(cache: Path, target: Path, output: Path) -> str:
    require(sys.platform == "linux" and os.getuid() != 0, "unprivileged Linux QA only")
    output = output.absolute()
    require(output.resolve() == output, "indirect output")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    report = dict(schema=SCHEMA, started=now(), stage="build", inventory=REVIEWED,
                  launched=False, sandboxGatePassed=False, retained=False, cleanup=False,
                  sources=source_digests(), writerInputs=rust_handoff.inputs())
    root = None
    try:
        print("Building the QA writer and installer offline", flush=True)
        tool, report["writer"] = rust_handoff.build(output, target)
        runner, report["installer"] = installer_binary.build(ROOT / "src-tauri", output)
        report["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, report["sources"])
        require(rust_handoff.inputs() == report["writerInputs"] and source_digests() == report["sources"],
                "inputs changed during build")
        report["stage"] = "package"
        candidate = reviewed_candidate(cache)
        with private_directory(sum(row["bytes"] for row in candidate.files.values())) as root:
            print("Writing and inspecting both full-size Rust ZIPs", flush=True)
            package = rust_handoff.write(root, candidate, tool, output, report)
            print("Verifying QA signature and initial installation", flush=True)
            lifecycle(package, output, runner, report)
        require(rust_handoff.inputs() == report["writerInputs"] and source_digests() == report["sources"],
                "inputs changed during exercise")
        report["stage"] = "complete"
    finally:
        report.update(finished=now(), cleanup=root is not None and not os.path.lexists(root))
        with (output / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True)
    require(report["cleanup"], "temporary directory not removed")
    return digest(output / "receipt.json")


def check_summary(data):
    require(data["schema"] == SCHEMA and data["inventory"] == REVIEWED and data["stage"] == "complete"
            and data["cleanup"] is data["retained"] is True and data["launched"] is data["sandboxGatePassed"] is False,
            "not a completed installation-only exercise")
    base, update = data["base"], data["update"]
    for item, version in ((base, VERSION), (update, NEXT)):
        require(item["version"] == version and item["programs"] == sorted(EXECUTABLES)
                and type(item["files"]) is int and item["files"] == 237
                and type(item["bytes"]) is type(item["uncompressed"]) is int
                and 0 < item["bytes"] < item["uncompressed"], "unexpected archive summary")
    hashes = [data["qaPublicKeySha256"], data["initialPointer"], data["restoredPointer"],
              data["writer"]["sha256"], base["sha256"], update["sha256"],
              base["envelopeSha256"], update["envelopeSha256"]]
    require(all(re.fullmatch(r"[0-9a-f]{64}", h) for h in hashes) and len(set(hashes)) == len(hashes)
            and data["restoredRuntime"] == "linux-" + base["sha256"][:20]
            and data["upgrade"]["rejected"] == ["missing", "changed", "link"]
            and data["upgrade"]["rolledBack"] == update["sha256"], "bad compressed install or rollback")
    return base["sha256"], update["sha256"]


def replay(directory: Path, pin: str):
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", pin))
    base, update = check_summary(data)
    check_installer(archive, data)
    require(data["writerInputs"] == rust_handoff.inputs(), "different packaging code")
    archive.read("writer-build.log", data["writer"]["logSha256"])
    rust_handoff.check_log(archive.read("writer.log", data["writerLogSha256"]), base, update)
    for key, action in (("install", "install"), ("upgrade", "update"), ("remove", "remove")):
        item = data[key]
        require(item["action"] == action and item["archive"] == base, "different installer or archive")
        check_log(archive.read(action + ".log", item["logSha256"]).decode("utf-8"), action, base, update)
    archive.finish()
    return dict(receipt=pin, files=len(archive.names), bytes=[data[k]["bytes"] for k in ("base", "update")],
                retained=True, launched=False, sandboxGatePassed=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    prepare = commands.add_parser("run")
    prepare.add_argument("cache", type=Path)
    prepare.add_argument("packager_target", type=Path)
    prepare.add_argument("output", type=Path)
    review = commands.add_parser("review")
    review.add_argument("directory", type=Path)
    review.add_argument("sha256")
    options = parser.parse_args()
    if options.command == "run":
        print(run(options.cache, options.packager_target, options.output))
    else:
        print(json.dumps(replay(options.directory, options.sha256), sort_keys=True))
