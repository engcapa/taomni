"""Exercise two signed SDK versions with the real Linux desktop, offline.

One private installer profile and a separate, retained Core profile. Link
one QA desktop before installation, then restart that same image twice.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from dataclasses import replace
import hashlib
import json
import os
from pathlib import Path
import tempfile
import time

import run_sdk
import sdk_bundle as bundle
import build_owner
import cold_profile
import installer_binary
import installer_inputs
import runtime_tree
import service_scope
from distribution import digest, index_hash, regular, require
from probe import source_digests
from receipt_replay import parse
from replace_runtime import sentinel
from runtime_image import CLIENT, HOST, check_root
from signed_package import ROOT, Signer, _archive, check_version, private_directory, reviewed_candidate


SCHEMA = "taomni-linux-cef-sdk-upgrade-v3"
WINDOW = 7 * 86400
STAGES = cold_profile.STAGES


def changed(old: dict, new: dict) -> bool:
    return (old.keys() == new.keys() and {HOST, CLIENT} <= old.keys()
            and all((old[k] != new[k]) == (k in (HOST, CLIENT)) for k in old))


def seal(original, host: Path, record: dict, root: Path, signer: Signer, pin: bundle.Pin):
    require(bundle.pinned(index_hash(record)) == pin and bundle.version(record) == pin.version,
            "unexpected SDK version")
    with bundle.staged(original, host, record, root) as candidate:
        proof = _archive(candidate, root, signer, pin.version)
        require(proof["sha256"] == pin.archive and proof["bytes"] == pin.size,
                "changed SDK upgrade package")
    return bundle.Package(root, candidate, proof, signer.public)


@contextmanager
def signed_pair(cache: Path, display: Path, cpu: Path):
    original = reviewed_candidate(cache)
    first, second = (bundle.variant(original, host) for host in (display, cpu))
    require(changed(first["files"], second["files"]), "same entry or changed SDK resources")
    largest = max(sum(f["bytes"] for f in r["files"].values()) for r in (first, second))
    with private_directory(largest) as root:
        signer = Signer()
        old = seal(original, display, first, root, signer, bundle.DISPLAY)
        new = seal(original, cpu, second, root, signer, bundle.CPU)
        del signer
        yield old, new


def deadline(package, before: int, after: int) -> int:
    path = package.module / "active.json"
    require(path.resolve() == path and 1 <= regular(path).st_size <= 4096, "unexpected SDK pointer")
    data = parse(path.read_bytes())
    until = data.get("rollbackUntil")
    require(type(until) is int and before <= until - WINDOW <= after
            and data == bundle.activation(bundle.CPU, until), "unexpected rollback window")
    return until


def confirm(old, new, marker, old_runtime, new_runtime):
    sentinel(old, marker)
    for package, runtime in ((old, old_runtime), (new, new_runtime)):
        check_version(package.module, package.candidate, package.base)
        runtime_tree.check_files(runtime, package.candidate)


def exercise_stage(stage: str, package, runtime, target: Path, linked: dict, resources: Path,
                   output: Path, info: dict, shared: cold_profile.Shared, support):
    pin = package.pin
    require(stage in STAGES and (stage == "upgraded") == (pin == bundle.CPU)
            and (stage == "original") == (package.rollback_until is None),
            "unexpected SDK stage")
    print("Checking SDK activation", stage, flush=True)
    stamp = bundle.check_install(package)
    bound = bundle.identity(pin, package.base["envelopeSha256"], package.rollback_until)
    require(stamp == bound["pointer"] and runtime.name == "linux-" + pin.archive[:20],
            "SDK runtime does not match its activation")
    require(digest(target) == linked["owner"] and pin.inventory in linked["inventories"],
            "changed desktop or unknown SDK inventory")
    desktop = dict(linked, inventory=pin.inventory)
    result = run_sdk.take(package, runtime, stamp, target, resources, output, "close",
                          support=support, stage=stage, shared=shared)
    require(digest(target) == linked["owner"] and result["guardsComplete"] is True
            and result["activation"] == stamp and result["exited"] == result["tracked"]
            and result["profileReleased"] is True and result["unrelatedSurvived"] is True
            and result["desktopAvailable"] is True and result["desktopReadPixels"] is (pin == bundle.CPU),
            "missing stopped SDK or active display")
    require(bundle.check_install(package) == stamp, "SDK activation changed during observation")
    info["stages"].append(dict(stage=stage, bound=bound, desktop=desktop, launch=result,
                               runtime=runtime.name, retained=True))


def exercise(root: Path, cache: Path, display: Path, cpu: Path, output: Path):
    require(os.getuid() != 0 and output.resolve() == output, "private output required")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    inputs = source_digests()
    owner = build_owner.sources(root)
    info = dict(schema=SCHEMA, sdk=run_sdk.sdk_sources(), sources=inputs, stages=[],
                sandboxGatePassed=False, fixtureReleased=False, cleanup=False, complete=False)
    profile = None

    def stable():
        require(inputs == source_digests() and owner == build_owner.sources(root)
                and info["sdk"] == run_sdk.sdk_sources(), "changed SDK or desktop source")

    try:
        info["guardKernel"] = service_scope.run()
        app, _ = build_owner.desktop(root)
        print("Building the QA installer", flush=True)
        runner, info["installer"] = installer_binary.build(ROOT / "src-tauri", output)
        info["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, inputs)
        stable()
        print("Signing SDK predecessor and replacement", flush=True)
        with (signed_pair(cache, display, cpu) as (old, new),
              tempfile.TemporaryDirectory(dir=cache, prefix="sdk-upgrade-") as folder):
            profile = old.root
            print("Linking one Taomni desktop before installation", flush=True)
            target, linked, support = build_owner.build(root, cache, Path(folder), sdk_package=old, update=new)
            owner_file = target.stat()
            info["linked"] = linked["owner"]
            shared = cold_profile.Shared(Path(folder))
            launch = (target, linked, app.parent / "resources", output, info, shared, support)
            info.update(base=old.base, update=new.base,
                        qaPublicKeySha256=hashlib.sha256(old.public.encode()).hexdigest())
            info["install"] = bundle.install(old, output, "install", runner)
            marker = sentinel(old)
            with bundle.materialized(old) as (first, _):
                exercise_stage("original", old, first, *launch)
                sentinel(old, marker)
            original = first.stat()
            stable()
            before = int(time.time())
            info["upgrade"] = bundle.install(new, output, "upgrade", runner)
            after = int(time.time())
            until = deadline(new, before, after)
            info["window"] = dict(before=before, after=after, until=until)
            upgraded = replace(new, rollback_until=until)
            with bundle.materialized(upgraded) as (second, _):
                confirm(old, new, marker, first, second)
                exercise_stage("upgraded", upgraded, second, *launch)
            confirm(old, new, marker, first, second)
            stable()
            info["rollback"] = bundle.install(new, output, "rollback", runner)
            restored = replace(old, rollback_until=until)
            require(os.path.samestat(first.stat(), original), "replaced predecessor runtime")
            confirm(old, new, marker, first, second)
            exercise_stage("restored", restored, first, *launch)
            confirm(old, new, marker, first, second)
            require(os.path.samestat(first.stat(), original), "restored runtime changed")
            info["uninstall"] = bundle.install(restored, output, "remove", runner)
            sentinel(old, marker)
            info["profileState"] = shared.final()
            require(os.path.samestat(owner_file, target.stat()) and digest(target) == info["linked"],
                    "replaced desktop between SDK activations")
            require(not any(os.path.lexists(old.module / name) for name in ("versions", "runtime")),
                    "SDK removal left code")
        stable()
        require(not os.path.lexists(folder), "leftover cold desktop profile")
        info["complete"] = True
    finally:
        info["cleanup"] = profile is not None and not os.path.lexists(profile)
        with (output / "receipt.json").open("x") as out:
            json.dump(info, out, sort_keys=True, indent=2)
    require(info["cleanup"], "leftover SDK profile")
    print("Receipt", digest(output / "receipt.json"), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "cache", "display", "cpu", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    exercise(args.desktop, args.cache, args.display, args.cpu, args.output)
