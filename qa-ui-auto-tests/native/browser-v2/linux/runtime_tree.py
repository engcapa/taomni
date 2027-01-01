"""Exclusive local materialization from the verified QA installation, never the SDK."""
from __future__ import annotations

from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import stat
import tempfile

from build_candidate import Candidate
from distribution import digest, index_hash, regular, relative, require, verify_tree
from runtime_image import CLIENT, EXECUTABLES, HOST, check_machine, check_root, inspect_runtime
from publication import budget, copy_file, publish
from signed_package import Package, REVIEWED, check_install


def check_tree(root: Path, package: Package) -> None:
    require(index_hash(package.candidate.record) == REVIEWED, "unknown QA package")
    check_files(root, package.candidate)


def check_files(root: Path, candidate: Candidate) -> None:
    check_root(root, executable=True)
    files = candidate.files
    for name in (HOST, CLIENT, "libcef.so", "libvulkan.so.1", "libvk_swiftshader.so"):
        check_machine(root / name)
    for name in files:
        mode = regular(root / relative(name)).st_mode
        require(stat.S_IMODE(mode) == (0o500 if name in EXECUTABLES else 0o400),
                "incorrect runtime file mode")
    verify_tree(root, files)
    require(inspect_runtime(root) == candidate.record["images"], "untrusted runtime image")


def stage_files(package: Package, root: Path) -> None:
    stage_payload(package.installed, package.candidate, root)


def stage_payload(installed: Path, candidate: Candidate, root: Path) -> None:
    budget(root, candidate.files)
    for name, metadata in candidate.files.items():
        target = root / relative(name)
        target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        check_root(target.parent, executable=True)
        copy_file(installed / "runtime" / name, target, metadata, name in EXECUTABLES)
    for folder in (root / "locales", root):
        fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def runtime_parent(package: Package) -> Path:
    parent = package.module / "runtime"
    parent.mkdir(mode=0o700, exist_ok=True)
    check_root(parent, executable=True)
    return parent


def publish_active(package: Package, pointer: str, temporary: Path, target: Path):
    require(digest(package.module / "active.json") == pointer, "stale active version")
    publish(temporary, target)


@contextmanager
def materialized(package: Package, *, updated: bool):
    pointer = check_install(package, updated=updated)
    parent = runtime_parent(package)
    target = parent / ("linux-" + package.base["sha256"][:20])
    with tempfile.TemporaryDirectory(dir=parent, prefix=".incoming-") as name:
        temporary = Path(name)
        stage_files(package, temporary)
        check_tree(temporary, package)
        publish_active(package, pointer, temporary, target)
    try:
        check_tree(target, package)
        yield target
        check_tree(target, package)
        require(check_install(package, updated=updated) == pointer, "installation changed")
    finally:
        require(target.resolve() == target and shutil.rmtree.avoids_symlink_attacks,
                "unsafe runtime cleanup")
        shutil.rmtree(target)


@contextmanager
def fault(root: Path, item: str, kind: str):
    """Damage a disposable, unpublished copy. Never mutate versions/ or its proof."""
    path = root / item
    saved = root.parent / "saved-entry"
    if kind in ("missing", "symlink", "hardlink"):
        require(not os.path.lexists(saved), "refuse a pre-existing fault control")
        path.rename(saved)
        try:
            if kind == "symlink":
                path.symlink_to(saved)
            elif kind == "hardlink":
                os.link(saved, path)
            yield
        finally:
            path.unlink(missing_ok=True)
            saved.rename(path)
    else:
        mode = stat.S_IMODE(regular(path).st_mode)
        offset = 18 if kind == "machine" else 512
        try:
            path.chmod(0o600)
            with path.open("r+b") as stream:
                stream.seek(offset)
                original = stream.read(1)
                require(len(original) == 1, "invalid control offset")
                stream.seek(offset)
                stream.write(bytes([original[0] ^ 1]))
                stream.flush()
                path.chmod(mode)
                try:
                    yield
                finally:
                    stream.seek(offset)
                    stream.write(original)
        finally:
            path.chmod(mode)


def refusal_matrix(package: Package, published: Path) -> dict:
    parent = published.parent
    before = digest(package.module / "active.json")
    reference = published.stat()
    rejected = []
    checks = (
        ("missing", HOST), ("missing", CLIENT), ("machine", HOST),
        ("machine", CLIENT), ("machine", "libcef.so"), ("changed", "libcef.so"),
        ("symlink", "icudtl.dat"), ("hardlink", "resources.pak"), ("missing", "CREDITS.html"),
    )
    with tempfile.TemporaryDirectory(dir=parent, prefix=".matrix-") as temp:
        trial = Path(temp)
        stage_files(package, trial)
        check_tree(trial, package)
        for kind, item in checks:
            with fault(trial, item, kind):
                try:
                    check_tree(trial, package)
                except (FileNotFoundError, ValueError) as failure:
                    if kind == "missing":
                        require(isinstance(failure, FileNotFoundError)
                                and failure.filename == str(trial / item), "incorrect missing file")
                    else:
                        reason = {"machine": "x86-64", "changed": "file mismatch",
                                  "symlink": "single-link", "hardlink": "single-link"}[kind]
                        require(reason in str(failure), "unexpected rejection")
                    rejected.append([kind, item])
                else:
                    raise ValueError("admitted a damaged runtime")
            require(os.path.samestat(reference, published.stat()) and
                    digest(package.module / "active.json") == before, "published state changed")
        size = budget(trial, package.candidate.files)
        try:
            budget(trial, package.candidate.files, size - 1)
        except ValueError as failure:
            require("quota" in str(failure), "unexpected space check")
            rejected.append(["quota", size - 1])
        else:
            raise ValueError("admitted an insufficient byte budget")
        check_tree(trial, package)
        try:
            publish(trial, published)
        except FileExistsError:
            rejected.append(["rename", "existing-target"])
        else:
            raise ValueError("overwrote the live tree")
        check_tree(published, package)
        require(os.path.samestat(reference, published.stat()) and
                digest(package.module / "active.json") == before, "publication not stable")
    return {"bytes": size, "rejected": rejected, "activeUnchanged": True}
