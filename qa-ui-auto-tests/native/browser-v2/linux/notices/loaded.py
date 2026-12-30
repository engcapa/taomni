"""Compare verified Linux sample mappings with the exact receiver and runtime BOM.

Use only the cache and machine which produced the independent observation.
Even complete samples cannot prove continuous observation or sandbox safety.
"""

from __future__ import annotations

import argparse
from hashlib import sha256
import os
from pathlib import Path
import sys

from distribution import canonical, digest, require
from mapped_system import NAME, check_graphics, check_sample, metadata
from notices import bom, receiver
from notices.receiver import checked_file
from receipt_replay import Archive, case, parse, reconcile
from runtime_image import SYSTEM


def required(images, links, libraries) -> tuple[set, set]:
    """Walk DT_NEEDED from the actual mapped subset of runtime images."""
    graph = {item["ref"]: item["dependsOn"] for item in links}
    require(len(graph) == len(links) and images and images == sorted(set(images)),
            "invalid runtime root set")
    pending = {bom.file_ref(image) for image in images}
    visited = set()
    bundled, system = set(), set()
    while pending:
        edge = pending.pop()
        visited.add(edge)
        if edge.startswith("runtime/"):
            require(edge in graph, "unreviewed runtime mapping")
            bundled.add(edge.removeprefix("runtime/"))
            pending.update(set(graph[edge]).difference(visited))
        else:
            key = edge.removeprefix("abi/")
            require(edge.startswith("abi/") and key in libraries, "unreviewed system dependency")
            item = libraries[key]
            system.add(item["target"])
            pending.update({"abi/" + name for name in item["needed"]}.difference(visited))
    return bundled.difference(images), system


def compare(sample: dict, links: list, libraries: dict, seen: dict) -> dict:
    check_sample(sample, seen)
    static = {info["target"]: info for info in libraries.values()}
    require(len(static) == len(libraries), "ambiguous static identity")
    for name, file in sample["systemFiles"].items():
        if name in static:
            require(all(file[k] == static[name][k] for k in ("bytes", "sha256")),
                    "mapped receiver file changed")
    roles = []
    for row in sample["roles"]:
        missing, expected = required(row["runtimeImages"], links, libraries)
        actual = set(row["systemImages"])
        roles.append({
            "pid": row["pid"], "start": row["start"], "role": row["role"],
            "runtimeImages": row["runtimeImages"], "expected": len(expected), "mapped": len(actual),
            "missingBundled": sorted(missing), "missing": sorted(expected - actual),
            "extra": sorted(actual - expected),
        })
    gaps = len(sample["gaps"])
    require(gaps + len(roles) == sample["processCount"], "incomplete role accounting")
    return {"roles": roles, "gaps": gaps}


def verify_file(name, row):
    """Never use an arbitrary pathname or a search directory from a receipt."""
    require(len(name) <= 255 and NAME.fullmatch(name), "invalid system image")
    path = SYSTEM / name
    require(checked_file(path, SYSTEM) == path, "redirected system image")
    info = path.lstat()
    require((row["major"], row["minor"], row["inode"], row["bytes"]) ==
            (os.major(info.st_dev), os.minor(info.st_dev), info.st_ino, info.st_size)
            and row["sha256"] == digest(path)
            and metadata(info) == metadata(path.lstat()), "system mapping is no longer reproducible")


def actual_packages(seen: dict) -> dict:
    # dpkg owns the concrete path. A mapped target need not itself be the
    # SONAME of the library. Extra mappings are not inferred dependency edges.
    files = {}
    for name, item in seen.items():
        verify_file(name, item)
        files[name] = {"target": name, "sha256": item["sha256"]}
    packages = receiver.bind_packages(files)
    for name, item in seen.items():
        verify_file(name, item)
        item["owner"] = files[name]["owner"]
    return packages


def audit(cache: Path, directory: Path, receipt_hash: str, receiver_hash: str) -> dict:
    # First cover every referenced artifact and the exact code revision.
    replay = reconcile(directory, receipt_hash)
    document = bom.audit(cache.absolute())
    static = receiver.inventory(document)
    require(sha256(canonical(static) + b"\n").hexdigest() == receiver_hash, "different receiver")
    _, links = receiver.requirements(document)
    archive = Archive(directory)
    manifest = parse(archive.read("receipt.json", receipt_hash))
    records = {}
    seen, pointers = {}, set()
    for item in manifest["controls"] + manifest["compositors"]:
        backend = item["backend"]
        name = ("" if backend == "Xvfb" else backend + "-") + item["topology"]
        require(name in replay["controls"] and name not in records, "unexpected control")
        raw = case(archive, name, item, pointers, backend)
        require(len(raw["samples"]) == 3, "missing receiver sample")
        for sample in raw["samples"]:
            check_graphics(sample)
        records[name] = [compare(sample, links, static["libraries"], seen) for sample in raw["samples"]]
    require(set(records) == set(replay["controls"]) and len(records) == 6, "different matrix")
    packages = actual_packages(seen)
    for name, item in static["packages"].items():
        if name in packages:
            require(packages[name] == item, "package changed after mapping")
    targets = {item["target"] for item in static["libraries"].values()}
    return {
        "format": "taomni-linux-qa-loaded-v1", "receiptSha256": receipt_hash,
        "receiverSha256": receiver_hash, "cycloneDxSha256": static["cycloneDxSha256"],
        "continuousObservation": False, "completeSbom": False, "sandboxGatePassed": False,
        "outsideStaticSet": sorted(set(seen) - targets), "unseen": sorted(targets - set(seen)),
        "libraries": seen, "packages": packages, "controls": records,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("receipt_sha256")
    parser.add_argument("receiver_sha256")
    options = parser.parse_args()
    require(os.geteuid() != 0, "unprivileged observation required")
    result = audit(options.cache, options.directory, options.receipt_sha256, options.receiver_sha256)
    sys.stdout.buffer.write(canonical(result) + b"\n")
