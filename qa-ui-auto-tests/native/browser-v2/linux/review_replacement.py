"""Reconcile a Linux signed replacement receipt without opening or starting installed code."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re

from distribution import require
from receipt_replay import ARCHIVE, PAYLOAD, Archive, check_installer, check_log, parse
from replace_runtime import NEW_ARCHIVE, OLD_ARCHIVE, SCHEMA, STAGES
from runtime_image import CLIENT, EXECUTABLES, HOST
from signed_package import NEXT, PREVIOUS, REVIEWED, VERSION


PRIOR = {
    HOST: "d954e9ae1cea355f6cee019f75e36a2548704ec30f9fd04d1399001c103ba20d",
    CLIENT: "e20ac253f6f7be4e68166200db3351f7927d176d9ad0643707a9b178ae03573a",
}
CURRENT = {
    HOST: "72f89018564d0c96f597533835e9cf26265609f0ce82bb07742bdf6398b7ef59",
    CLIENT: "68a437353bfdd7d01f8ec049bba30428e79ae79587a1583239c7786c9d692b3a",
}
VENDOR = {
    "libcef.so": ("bb53fd6cb222177012dd6ef41186ccb6abe6f19d2beabea22a2c8606bec353a3", "2.25"),
    "libvk_swiftshader.so": ("988f57a051c7f29f45ffc232d2bb16525cd072fbedd6b7c98c23070fa63f3148", "2.17"),
    "libvulkan.so.1": ("c080723b680c19e7756d985257a50c260c52823bd7dc9f8802df8b023c6a2672", "2.16"),
}


def is_digest(value) -> bool:
    return isinstance(value, str) and re.fullmatch("[a-f0-9]{64}", value) is not None


def verify_pair(row: dict):
    require(row["changes"] == sorted(EXECUTABLES) and is_digest(row["qaPublicKeySha256"]),
            "unrecognized replacement set")
    for build, key, pin, total, size, version, sha, binaries in (
            ("original", "base", PREVIOUS, 1_607_560_825, 1_607_647_165, VERSION, OLD_ARCHIVE, PRIOR),
            ("replacement", "update", REVIEWED, PAYLOAD, ARCHIVE, NEXT, NEW_ARCHIVE, CURRENT)):
        metadata = row[build]
        package = row[key]
        images = {name: {"sha256": value, "glibc": "2.38"} for name, value in binaries.items()}
        images.update({name: {"sha256": value, "glibc": abi} for name, (value, abi) in VENDOR.items()})
        require(metadata["candidate"] == "candidate-" + pin[:20] and metadata["images"] == images
                and metadata["files"] == 234 and metadata["bytes"] == total
                and metadata["inventorySha256"] == pin, "inconsistent candidate")
        require(package["version"] == version and package["sha256"] == sha and package["bytes"] == size
                and is_digest(package["envelopeSha256"]), "incorrect package identity")
    require(row["base"]["envelopeSha256"] != row["update"]["envelopeSha256"], "same signature")


def verify_sequence(row: dict):
    require(row["schema"] == SCHEMA and row["stage"] == "complete" and row["platform"] == "x86_64"
            and row["sandboxGatePassed"] is False and row["launched"] is False
            and all(row[k] is True for k in ("staleRejected", "cleanup", "retained")),
            "incomplete replacement")
    pointers = set()
    require(isinstance(row["active"], list) and len(row["active"]) == 3, "missing activation")
    for stage, item in zip(STAGES, row["active"], strict=True):
        version, inventory, sha, binaries = ((NEXT, REVIEWED, NEW_ARCHIVE, CURRENT)
                                            if stage == "replacement" else (VERSION, PREVIOUS, OLD_ARCHIVE, PRIOR))
        require(item["stage"] == stage and item["version"] == version and item["inventory"] == inventory
                and item["archive"] == sha and item["runtime"] == "linux-" + sha[:20]
                and item["entries"] == binaries and item["retained"] is True
                and is_digest(item["activationSha256"]), "wrong active tree")
        pointers.add(item["activationSha256"])
    # Rollback records the prior version in addition to restoring the first image set.
    require(len(pointers) == 3, "activation history lost")


def replay(folder: Path, expected: str) -> dict:
    archive = Archive(folder)
    row = parse(archive.read("receipt.json", expected))
    verify_pair(row)
    verify_sequence(row)
    check_installer(archive, row)
    for action in ("install", "replace", "restore", "remove"):
        item = row[action]
        expected_sha = NEW_ARCHIVE if action == "replace" else OLD_ARCHIVE
        require(item["action"] == action and item["archive"] == expected_sha, "operation mismatch")
        text = archive.read(action + ".log", item["logSha256"]).decode("utf-8")
        check_log(text, action, OLD_ARCHIVE, NEW_ARCHIVE)
    archive.finish()
    return dict(receipt=expected, changed=row["changes"], sequence=[a["stage"] for a in row["active"]],
                launched=False, retained=True, staleRejected=True, sandboxGatePassed=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("sha256")
    options = parser.parse_args()
    print(json.dumps(replay(options.directory, options.sha256), sort_keys=True))
