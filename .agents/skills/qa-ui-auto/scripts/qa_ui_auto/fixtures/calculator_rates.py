"""A single signed native QA case may seed and remove its own synthetic file.

No path, payload or command is supplied by the testcase. The installation,
consent, IPC and cache reads use the ordinary Settings and Agents surfaces.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import stat

from .backup_policy import isolated_data_root
from ..steps import StepError

CASE = "TC-AGENT-RATES-01"
SAMPLE = b'{"schema":1,"date":"2026-11-30","base":"EUR","rates":{"EUR":"1","USD":"1.27","CAD":"1.46","CHF":"0.93","GBP":"0.85"}}'
DIGEST = hashlib.sha256(SAMPLE).hexdigest()


def require(test, detail):
    if not test:
        raise StepError(f"Calculator cache fixture refused {detail}")


def identity(meta):
    device, inode = getattr(meta, "st_dev", None), getattr(meta, "st_ino", None)
    require(isinstance(device, int) and device >= 0 and isinstance(inode, int) and inode > 0,
            "a missing file identity")
    return device, inode


def observe(path: Path, directory: bool):
    meta = path.lstat()
    require(not stat.S_ISLNK(meta.st_mode) and not getattr(meta, "st_file_attributes", 0) & 0x400,
            "a symlink or reparse point")
    require(path.resolve(strict=True) == path, "a redirected path")
    require(stat.S_ISDIR(meta.st_mode) if directory else stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1,
            "a non-ordinary directory or file")
    identity(meta)
    return meta


def absent(path: Path):
    try:
        path.lstat()
    except FileNotFoundError:
        return
    raise StepError("Calculator cache fixture will not touch an existing entry")


@dataclass
class Sample:
    root: Path
    root_id: tuple[int, int]
    folders: tuple = ()
    created: tuple = ()
    seeded: bool = False
    removed: bool = False
    descriptor: int | None = None
    parent: int | None = None

    @property
    def file(self):
        return self.root / "plugins" / "calculator" / "data" / "rates.json"

    def profile(self, owner):
        require(owner.case_id == CASE and self.root.name == "com.taomni.app.qa", "a non-QA case")
        report = Path(owner.report_root).resolve(strict=True)
        require(self.root.is_relative_to(report) and Path(owner.case_dir).resolve().parent == report,
                "a different run root")
        require(identity(observe(self.root, True)) == self.root_id and isolated_data_root(owner) == self.root,
                "a replaced or inactive QA profile")

    def parents(self, create=False):
        folders = []
        current = self.root
        for part in ("plugins", "calculator", "data"):
            current = current / part
            if create and part == "data":
                try:
                    current.mkdir(mode=0o700)
                except FileExistsError:
                    pass
            folders.append(identity(observe(current, True)))
        if self.folders:
            require(tuple(folders) == self.folders, "a replaced parent")
        self.folders = tuple(folders)

    def seed(self, owner):
        self.profile(owner)
        require(not self.seeded and not self.removed, "a repeated seed")
        self.parents(create=True)
        absent(self.file)
        flags = os.O_RDWR | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
        if os.name == "posix":
            self.parent = os.open(self.file.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            require(identity(os.fstat(self.parent)) == self.folders[-1], "a redirected parent")
            self.descriptor = os.open(self.file.name, flags, 0o600, dir_fd=self.parent)
        else:
            self.descriptor = os.open(self.file, flags, 0o600)
        self.parents()
        meta = observe(self.file, False)
        require(identity(meta) == identity(os.fstat(self.descriptor)) and meta.st_size == 0,
                "an unexpected file")
        require(os.write(self.descriptor, SAMPLE) == len(SAMPLE), "a partial seed")
        os.fsync(self.descriptor)
        meta = os.fstat(self.descriptor)
        self.created = identity(meta), meta.st_mtime_ns
        self.seeded = True
        self.verify(owner)

    def verify(self, owner):
        self.profile(owner)
        self.parents()
        require(self.seeded and not self.removed and self.descriptor is not None, "an inactive seed")
        meta = observe(self.file, False)
        held = os.fstat(self.descriptor)
        require((identity(meta), meta.st_mtime_ns) == self.created and identity(meta) == identity(held)
                and meta.st_size == len(SAMPLE) and held.st_nlink == 1, "a replaced or modified cache")
        os.lseek(self.descriptor, 0, os.SEEK_SET)
        require(os.read(self.descriptor, len(SAMPLE) + 1) == SAMPLE, "a changed synthetic payload")

    def clear(self, owner):
        self.verify(owner)
        if os.name == "posix":
            require(identity(os.fstat(self.parent)) == self.folders[-1], "a lost parent")
            os.unlink(self.file.name, dir_fd=self.parent)
        else:
            self.close()
            self.parents()
            meta = observe(self.file, False)
            require((identity(meta), meta.st_mtime_ns) == self.created
                    and meta.st_size == len(SAMPLE) and self.file.read_bytes() == SAMPLE, "a stale cache")
            self.file.unlink()
        self.close()
        absent(self.file)
        self.removed = True

    def close(self):
        for attr in ("descriptor", "parent"):
            descriptor = getattr(self, attr)
            if descriptor is not None:
                os.close(descriptor)
                setattr(self, attr, None)


def check_package(proof):
    # The signed archive fixture verifies provenance. Bind its result to
    # this reviewed release before looking at the isolated data directory.
    require(isinstance(proof, dict) and proof.get("id") == "taomni-plugin-calculator"
            and proof.get("slug") == "calculator" and proof.get("version") == "0.1.2"
            and proof.get("trust") == "plugins.updater.pubkey",
            "an unsupported Calculator package")


def setup(ctx):
    require(ctx.case_id == CASE and {"reset_db", "calculator_signed", "calculator_rates_file"} <= set(ctx.fixtures)
            and "calculator_archive" in ctx.values and "calculator_signature" in ctx.values,
            "missing signed Calculator provenance")
    proof = json.loads((Path(ctx.case_dir) / "calculator-package.json").read_text(encoding="utf-8"))
    check_package(proof)
    root = isolated_data_root(ctx)
    sample = Sample(root, identity(observe(root, True)))
    sample.profile(ctx)
    current = sample.root
    for component in ("plugins", "calculator", "data"):
        current = current / component
        try:
            observe(current, True)
        except FileNotFoundError:
            break
    else:
        absent(sample.file)
    ctx.calculator_rates_file = sample
    ctx.values.update(calculator_rates_path=sample.file.as_posix(), calculator_rates_hash=DIGEST)


def teardown(ctx):
    sample = getattr(ctx, "calculator_rates_file", None)
    if not isinstance(sample, Sample):
        return
    try:
        if sample.seeded and not sample.removed:
            sample.clear(ctx)
        if sample.removed:
            sample.profile(ctx)
            sample.parents()
            absent(sample.file)
    finally:
        sample.close()


def probe(ctx, args):
    owner = getattr(ctx, "fixture_context", None)
    sample = getattr(owner, "calculator_rates_file", None)
    require(isinstance(sample, Sample) and Path(owner.case_dir).resolve() == Path(ctx.case_dir).resolve(),
            "a foreign fixture")
    require(args in ({"phase": "seed"}, {"phase": "remove"}), "an unsupported step")
    if args["phase"] == "seed":
        sample.seed(owner)
        return "Created one exclusive synthetic Calculator cache in the current QA profile"
    sample.clear(owner)
    return "Verified the original synthetic cache contents and removed only that file"
