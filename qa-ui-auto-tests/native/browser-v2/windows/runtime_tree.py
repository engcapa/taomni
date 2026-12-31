"""Materialize an exclusive, version-bound execution tree outside versions/."""
from __future__ import annotations

from pathlib import Path
import secrets
import shutil
import stat
import tempfile

from candidate import (
    EXE, HOST, NEEDED, QA_IMAGES, VENDOR, authenticode, check_bootstrap, check_tree,
    distribution, notices, publish_verified, relative, require,
)
from package_qa import Package, VERSION


def inventory(package: Package) -> dict:
    entries = {}
    seen = set()
    for name, metadata in package.proof["inventory"].items():
        rel = relative(name, "runtime/")
        require(rel.casefold() not in seen, "runtime alias")
        seen.add(rel.casefold())
        require(metadata["bytes"] > 0 and metadata["bytes"] <= 512 * 1024**2, "asset size")
        entries[rel] = metadata
    require(NEEDED | QA_IMAGES | {VENDOR, "v8_context_snapshot.bin", "vk_swiftshader_icd.json"}
            <= entries.keys(), "missing CEF payload")
    require({name for name in entries if name.lower().endswith((".exe", ".dll"))}
            == QA_IMAGES | {VENDOR}, "unlisted executable")
    expected = notices(distribution(package.proof))
    require(all(entries[name]["sha256"] == digest for name, digest in expected.items()),
            "modified CEF notice")
    return entries


def copy_runtime(source: Path, base: Path, name: str, entries: dict, *,
                 byte_limit: int | None = None) -> Path:
    """Refuse any redirected ancestor, unlisted byte or pre-existing target."""
    relative(name, "")
    require("/" not in name and source.resolve() == source and base.resolve() == base,
            "unexpected runtime location")
    require(base.is_dir() and not getattr(base.lstat(), "st_file_attributes", 0)
            & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            "invalid runtime parent")
    check_tree(source, entries)
    check_bootstrap(source / EXE)
    if HOST in entries:
        check_bootstrap(source / HOST)
    required = sum(item["bytes"] for item in entries.values())
    available = shutil.disk_usage(base).free
    if byte_limit is not None:
        # A QA quota may reduce the observed space, never inflate it.
        available = min(available, byte_limit)
    require(available >= required, "insufficient materialization space")
    target = base / name
    with tempfile.TemporaryDirectory(dir=base, prefix=".partial-") as directory:
        stage = Path(directory)
        for key in entries:
            relative(key, "")
            dest = stage / key
            dest.parent.mkdir(parents=True, exist_ok=True)
            require(dest.resolve() == dest, "redirected runtime path")
            with (source / key).open("rb") as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)
        publish_verified(stage, target, entries)
    check_bootstrap(target / EXE)
    if HOST in entries:
        check_bootstrap(target / HOST)
    return target


def materialize(package: Package) -> Path:
    base = package.directory.parents[1] / "runtime"
    require(base.resolve() == base and base.is_relative_to(package.root), "redirected module owner")
    base.mkdir(exist_ok=True)
    name = VERSION + "-" + package.digest[:16] + "-" + secrets.token_hex(8)
    manifest = inventory(package)
    published = copy_runtime(package.directory / "runtime", base, name, manifest)
    expected = package.proof["signing"]
    require(authenticode(published, expected["certificateSha256"]) == expected,
            "materialized image identity mismatch")
    check_tree(published, manifest)
    return published


def verify_for_launch(package: Package, runtime: Path) -> None:
    base = package.directory.parents[1] / "runtime"
    require(runtime.parent == base and runtime.resolve() == runtime
            and runtime.name.startswith(VERSION + "-" + package.digest[:16] + "-"),
            "unexpected executable root")
    manifest = inventory(package)
    check_tree(runtime, manifest)
    check_bootstrap(runtime / EXE)
    check_bootstrap(runtime / HOST)
    proof = package.proof["signing"]
    verified = authenticode(runtime, proof["certificateSha256"], trusted=True)
    require(verified["qaImages"] == proof["qaImages"] and verified["policy"] == "Windows trusted QA",
            "cannot launch without Windows trust")
    check_tree(runtime, manifest)
