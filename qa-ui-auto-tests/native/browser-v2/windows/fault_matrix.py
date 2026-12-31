"""Prove failed materializations leave a real signed install and previous tree intact.

No CEF image is loaded. Mutations are confined to a second disposable copy.
The out-of-tree link target is another freshly created QA directory.
"""
import argparse
from collections.abc import Callable
import json
import os
from pathlib import Path
import secrets
import shutil
import struct
import sys
import tempfile

from candidate import CLIENT, EXE, HOST, WORK, check_tree, file_digest, identity, require
from package_qa import Package, installed, verify_active
from runtime_tree import copy_runtime, inventory, materialize


def junction(target: Path, link: Path) -> None:
    import _winapi
    require(not os.path.lexists(link) and target.is_dir() and target.resolve() == target
            and target.parent == link.parent.parent, "invalid isolated junction control")
    _winapi.CreateJunction(str(target), str(link))
    require(link.is_junction() and link.resolve() == target, "no actual Windows junction")


def wrong_machine(path: Path) -> None:
    """Make a non-launchable ARM64 header in the negative test copy only."""
    with path.open("r+b") as image:
        image.seek(60)
        pe_offset = struct.unpack("<I", image.read(4))[0]
        image.seek(pe_offset)
        require(image.read(6) == b"PE\0\0\x64\x86", "expected x64 image in control")
        image.seek(pe_offset + 4)
        image.write(struct.pack("<H", 0xAA64))


def exercise_faults(package: Package, receipt: dict) -> None:
    owner = package.directory.parents[1]
    active = owner / "active.json"
    baseline = active.read_bytes()
    previous = materialize(package)
    entries = inventory(package)
    base = previous.parent
    target = "fault-" + secrets.token_hex(8)
    receipt.update({"previous": previous.name, "failedTarget": target, "controls": {}})

    def unchanged():
        require(active.read_bytes() == baseline, "active pointer changed")
        require(not os.path.lexists(base / target), "rejected result was published")
        require(not list(base.glob(".partial-*")), "abandoned staging tree")
        check_tree(previous, entries)
        check_tree(package.directory / "runtime", entries)

    def reject(name: str, message: str, attempt: Callable[[], Path]):
        try:
            attempt()
        except ValueError as error:
            require(str(error) == message, f"unexpected rejection for {name}: {error}")
        else:
            raise ValueError(f"accepted invalid control {name}")
        unchanged()
        receipt["controls"][name] = {"reason": message, "previousIntact": True,
                                      "pointerIntact": True, "unpublished": True}

    with tempfile.TemporaryDirectory(dir=package.root, prefix="negative-") as work:
        root = Path(work)
        source = root / "runtime"
        shutil.copytree(previous, source)
        check_tree(source, entries)

        def copy():
            return copy_runtime(source, base, target, entries)

        helper = source / EXE
        saved = root / "saved.exe"
        helper.rename(saved)
        reject("missingBootstrap", "missing staged file", copy)
        saved.rename(helper)
        host = source / HOST
        host.rename(saved)
        reject("missingHost", "missing staged file", copy)
        saved.rename(host)

        client = source / CLIENT
        with client.open("r+b") as stream:
            stream.seek(0x2000)
            initial = stream.read(1)
            stream.seek(-1, 1)
            stream.write(bytes([initial[0] ^ 1]))
        reject("changedClient", "staging digest mismatch", copy)
        shutil.copyfile(previous / CLIENT, client)

        # Update the synthetic digest to isolate the architecture check.
        for image, reason in [(helper, "bootstrap is not Windows x64"),
                              (host, "bootstrap is not Windows x64"),
                              (client, "expected Windows x86_64 DLL")]:
            wrong_machine(image)
            wrong = {**entries, image.name: identity(image)}
            reject("wrongMachine-" + image.name, reason,
                   lambda: copy_runtime(source, base, target, wrong))
            shutil.copyfile(previous / image.name, image)

        asset = source / "resources.pak"
        linked = root / "outside.pak"
        os.link(asset, linked)
        reject("hardLink", "linked or special file", copy)
        linked.unlink()

        locales = source / "locales"
        outside = root / "outside-locales"
        locales.rename(outside)
        junction(outside, locales)
        reject("junction", "linked staging entry", copy)
        # Remove only the verified link itself. Never recurse into its target.
        require(locales.is_junction() and locales.resolve() == outside, "junction changed")
        locales.rmdir()
        outside.rename(locales)

        budget = sum(asset["bytes"] for asset in entries.values()) - 1
        receipt["injectedAvailableBytes"] = budget
        reject("insufficientReserve", "insufficient materialization space",
               lambda: copy_runtime(source, base, target, entries, byte_limit=budget))
        check_tree(source, entries)

        # A new valid attempt can use the formerly rejected name.
        published = copy()
        require(published == base / target and published != previous, "unexpected retry target")
        check_tree(published, entries)
        check_tree(previous, entries)
        require(active.read_bytes() == baseline, "valid retry changed active pointer")
        verify_active(package)
        receipt["recovered"] = True


def run(candidate: Path, expected: str) -> Path:
    require(sys.platform == "win32" and sys.version_info >= (3, 12),
            "requires Windows Python 3.12+ junction checks")
    require(candidate.parent == WORK and candidate.name.startswith("candidate-"), "invalid source")
    output = candidate / ("faults-" + secrets.token_hex(8))
    output.mkdir()
    print("Output", output, flush=True)
    receipt = {"buildReceiptSha256": expected, "passed": False,
               "runner": {p.name: file_digest(p) for p in Path(__file__).parent.glob("*.py")}}
    try:
        with installed(candidate, expected, output) as package:
            receipt["archiveSha256"] = package.digest
            exercise_faults(package, receipt)
        receipt["passed"] = True
    finally:
        (output / "faults.json").write_text(json.dumps(receipt, sort_keys=True, indent=2), "utf-8")
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    args = parser.parse_args()
    run(args.candidate.resolve(strict=True), args.receipt_sha256)
