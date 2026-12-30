"""Stage the offline controller with the QA desktop, never from the plugin.

The observer is staged at build time. The installed CEF process never
receives a checkout, SDK, compiler path, desktop profile or writable harness.
"""
from __future__ import annotations

from dataclasses import dataclass
import os
from pathlib import Path
import shutil
import stat

from distribution import digest, regular, require
from runtime_image import check_root

CONFIG = frozenset(("passwd", "group", "qa-fonts.conf", "hosts", "nsswitch.conf"))
DIRECTORIES = frozenset(("images", "harness", "empty-gio"))


def stamp(path: Path, mode: int) -> tuple:
    meta = path.lstat()
    require(meta.st_uid == os.getuid() and meta.st_mode == mode and path.resolve(strict=True) == path,
            "unexpected desktop support identity")
    return meta.st_dev, meta.st_ino, meta.st_mode, meta.st_size, meta.st_ctime_ns


def inspect(root: Path) -> tuple[dict, dict, tuple]:
    check_root(root, executable=False)
    directory = stat.S_IFDIR | 0o700
    before = stamp(root, directory)
    require({p.name for p in root.iterdir()} == CONFIG | DIRECTORIES, "unexpected desktop support")
    identities = [before]
    for folder in sorted(DIRECTORIES):
        path = root / folder
        identities.append(stamp(path, directory))
        require(folder == "harness" or not any(path.iterdir()), "occupied mount point")
    control = {}
    config = {}
    sources = sorted((root / "harness").iterdir())
    require(0 < len(sources) <= 64 and all(p.suffix == ".py" for p in sources), "invalid controller inventory")
    for path in sources + [root / name for name in sorted(CONFIG)]:
        script = path.parent == root / "harness"
        mode = stat.S_IFREG | (0o400 if script else 0o600)
        identity = stamp(path, mode)
        size = regular(path).st_size
        require(0 < size <= 1024**2, "oversized desktop support file")
        record = {"bytes": size, "sha256": digest(path)}
        require(stamp(path, mode) == identity, "support changed during observation")
        identities.append(identity)
        (control if script else config)[path.name] = record
    require(stamp(root, directory) == before, "replaced support directory")
    return control, config, tuple(identities)


@dataclass(frozen=True)
class Support:
    root: Path
    control: dict
    config: dict
    identities: tuple

    def verify(self, executable: Path) -> Path:
        require(executable == self.root.parent / "taomni" and self.root.name == "control-input"
                and inspect(self.root) == (self.control, self.config, self.identities),
                "not the original desktop support")
        return self.root


def prepare(target: Path, owner_scripts: tuple[Path, ...], expected: dict) -> Support:
    import offline
    check_root(target, executable=True)
    root = target / "control-input"
    root.mkdir(mode=0o700)
    offline.private_mounts(root)
    # No writable session output in a shared desktop input, even through
    # another read-only alias. The launcher creates it per lifetime.
    (root / "state").rmdir()
    (root / "images").mkdir(mode=0o700)
    for path in owner_scripts:
        dest = root / "harness" / path.name
        require(not os.path.lexists(dest), "duplicate controller source")
        regular(path)
        shutil.copyfile(path, dest)
    for script in (root / "harness").iterdir():
        regular(script)
        script.chmod(0o400)
    for name in CONFIG:
        regular(root / name)
        (root / name).chmod(0o600)
    result = Support(root, *inspect(root))
    require(result.control == expected, "controller differs from build inputs")
    return result
