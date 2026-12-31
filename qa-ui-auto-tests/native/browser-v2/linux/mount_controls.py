"""Reject real noexec and read-only Linux staging targets before publication.

Run explicitly on a Linux QA host with a sticky, noexec /run/lock tmpfs.
Only two private temporary directories are bound into the isolated check.
There is no package, CEF executable, shell command or profile input.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile

from distribution import digest, require
import entry_mounts
from publication import budget, copy_file, publish
from runtime_image import check_root
from storage_controls import BASE, MIB, verify_mount


LOCKS = Path("/run/lock")
NOEXEC = Path("/blocked")
READ_ONLY = Path("/protected")
MARKER = b"original-version"


def seed(parent: Path):
    check_root(parent, executable=False)
    (parent / "stage").mkdir(mode=0o700)
    (parent / "active").write_bytes(MARKER)


def unchanged(root: Path):
    require(set(root.iterdir()) == {root / "stage", root / "active"}
            and not list((root / "stage").iterdir())
            and (root / "active").read_bytes() == MARKER, "changed rejected destination")


def denied(root: Path, flag: int, reason: str, source: Path, item: dict) -> list[str]:
    paths = (root, root / "stage")
    for path in paths:
        check_root(path, executable=False)
        flags = os.statvfs(path).f_flag
        require(flags & (os.ST_NOEXEC | os.ST_RDONLY) == flag, "unexpected mount flags")
    if flag == os.ST_RDONLY:
        # Admission of a read-only, executable image must still be possible.
        check_root(root, executable=True)
    checks = {
        "budget": lambda: budget(root / "stage", {"entry": item}),
        "copy": lambda: copy_file(source, root / "stage/entry", item, False),
        "publish": lambda: publish(root / "stage", root / "new"),
    }
    for name, operation in checks.items():
        try:
            operation()
        except ValueError as error:
            require(str(error) == reason, "unexpected " + name + " failure")
        else:
            raise ValueError("mount incorrectly admitted for " + name)
        unchanged(root)
    return list(checks)


def exercise() -> dict:
    require(Path(__file__).resolve().parent == BASE and os.getuid() > 0 and os.getppid() == 1
            and os.readlink("/proc/1/exe").endswith("/bwrap")
            and not Path("/workspace").exists() and not Path("/home").exists(),
            "private Linux namespace required")
    work = Path("/tmp")
    verify_mount(work, 2 * MIB)
    source = work / "item"
    source.write_bytes(b"unpublished sample")
    source.chmod(0o600)
    item = {"bytes": source.stat().st_size, "sha256": digest(source)}
    report = {
        "noexec": denied(NOEXEC, os.ST_NOEXEC, "runtime mount is noexec", source, item),
        "readOnly": denied(READ_ONLY, os.ST_RDONLY, "runtime destination is read-only", source, item),
    }
    good = work / "good"
    good.mkdir(mode=0o700)
    seed(good)
    budget(good / "stage", {"entry": item})
    copy_file(source, good / "stage/entry", item, False)
    publish(good / "stage", good / "new")
    require(digest(good / "new/entry") == item["sha256"]
            and (good / "active").read_bytes() == MARKER, "clean retry failed")
    return dict(report, retry=True)


def run() -> dict:
    info = LOCKS.lstat()
    require(os.getuid() > 0 and stat.S_ISDIR(info.st_mode) and info.st_uid == 0
            and info.st_mode & stat.S_ISVTX and LOCKS.resolve() == LOCKS
            and os.statvfs(LOCKS).f_flag & os.ST_NOEXEC, "requires a sticky noexec /run/lock")
    here = Path(__file__).resolve().parent
    with (tempfile.TemporaryDirectory(dir=LOCKS, prefix="taomni-qa-") as locked,
          tempfile.TemporaryDirectory(dir="/tmp", prefix="taomni-qa-") as protected):
        for path in (locked, protected):
            seed(Path(path))
        cmd = [
            "/usr/bin/bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv",
            "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
            "--proc", "/proc", "--dev", "/dev", "--ro-bind", str(here), str(BASE),
            "--size", str(2 * MIB), "--tmpfs", "/tmp",
            "--bind", locked, str(NOEXEC), "--ro-bind", protected, str(READ_ONLY),
            "/usr/bin/python3", "-B", str(BASE / "mount_controls.py"), "--isolated",
        ]
        data = subprocess.check_output(cmd, env={"PATH": "/usr/bin:/bin"}, text=True, timeout=60)
        for path in (locked, protected):
            unchanged(Path(path))
    require(not os.path.lexists(locked) and not os.path.lexists(protected), "incomplete cleanup")
    result = json.loads(data)
    require(result == {"noexec": ["budget", "copy", "publish"],
                       "readOnly": ["budget", "copy", "publish"], "retry": True},
            "incomplete mount evidence")
    return dict(result, cleaned=True, entries=entry_mounts.run())


if __name__ == "__main__":
    print(json.dumps(exercise() if sys.argv[1:] == ["--isolated"] else run(), sort_keys=True))
