"""Observe the same temporary Core data across three cold SDK activations.

The desktop never receives the installer's writable profile. The outer QA
observer only reads a bounded Core generation marker, never the data store.
"""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import re

from distribution import regular, require
from receipt_replay import parse
from runtime_image import check_root
from signed_package import PROFILE

STAGES = ("original", "upgraded", "restored")


def directory(path: Path):
    check_root(path, executable=False)
    return path.lstat()


def marker(path: Path) -> tuple:
    first = regular(path)
    require(0 < first.st_size <= 512 and first.st_uid == os.getuid() and not first.st_mode & 0o7022,
            "invalid Core profile marker")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK)
    try:
        require(os.path.samestat(first, os.fstat(fd)), "changed Core marker")
        raw = os.read(fd, 513)
        last = os.fstat(fd)
        require(len(raw) == first.st_size == last.st_size and first.st_ctime_ns == last.st_ctime_ns
                and not os.read(fd, 1) and os.path.samestat(last, regular(path)), "unstable profile")
    finally:
        os.close(fd)
    state = parse(raw)
    require(state.keys() == {"formatVersion", "generation"} and type(state["formatVersion"]) is int
            and state["formatVersion"] == 1 and isinstance(state["generation"], str)
            and re.fullmatch(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", state["generation"]),
            "incorrect profile generation")
    return first.st_dev, first.st_ino, first.st_ctime_ns, hashlib.sha256(raw).hexdigest()


class Shared:
    """Create an empty private root adjacent to the single QA binary."""

    def __init__(self, root: Path):
        directory(root)
        require(root.name.startswith("sdk-upgrade-") and os.getuid() != 0, "unexpected switch root")
        self.home = root / "desktop-profile"
        self.data = self.home / "data"
        self.profile = self.data / PROFILE
        self.home.mkdir(mode=0o700)
        self.data.mkdir(mode=0o700)
        self._initial = directory(self.data)
        self._seen = None
        self.completed = 0

    def prepare(self, stage: str, target: Path) -> Path:
        require(self.completed < len(STAGES) and STAGES[self.completed] == stage
                and target == self.home.parent / "taomni", "unexpected cold launch")
        if self.completed:
            self.verify()
        else:
            require(self._seen is None and not any(self.data.iterdir()), "not a fresh desktop profile")
        require(os.path.samestat(self._initial, directory(self.data)), "changed desktop mount")
        return self.data

    def verify(self, *, first=False) -> str:
        require(os.path.samestat(self._initial, directory(self.data))
                and not os.path.lexists(self.data / "com.taomni.app"), "changed or non-QA application data")
        profile = directory(self.profile)
        current = (profile.st_dev, profile.st_ino, *marker(self.profile / ".profile-state.json"))
        if first:
            require(self.completed == 0 and self._seen is None, "repeated initial profile")
            self._seen = current
        require(current == self._seen and os.path.samestat(profile, directory(self.profile)),
                "different Core profile on restart")
        return current[-1]

    def finish(self, stage: str, digest: str):
        require(self.completed < len(STAGES) and stage == STAGES[self.completed] and self.verify() == digest,
                "missing or incorrect Core restart")
        self.completed += 1

    def final(self) -> str:
        require(self.completed == len(STAGES), "missing SDK transition")
        return self.verify()
