"""Private, same-directory publication primitives for disposable Linux QA trees."""
from __future__ import annotations

from contextlib import contextmanager
import ctypes
import hashlib
import os
from pathlib import Path
import stat

from distribution import regular, require
from runtime_image import check_root


def check_writable(flags: int) -> None:
    # The verified image will be mounted read-only for launch. Only the
    # staging destination and its publication parent must be writable.
    require(not flags & os.ST_NOEXEC, "runtime mount is noexec")
    require(not flags & os.ST_RDONLY, "runtime destination is read-only")


@contextmanager
def directory(root: Path):
    check_root(root, executable=True)
    snapshot = root.lstat()
    descriptor = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        require(os.path.samestat(snapshot, os.fstat(descriptor)), "replaced private parent")
        check_writable(os.fstatvfs(descriptor).f_flag)
        yield descriptor
        require(os.path.samestat(snapshot, root.lstat()), "publication parent changed")
    finally:
        os.close(descriptor)


def publish(source: Path, target: Path) -> None:
    """Never replace a target, including an existing empty directory or a dangling link."""
    require(source.parent == target.parent and source != target and target.name not in ("", ".", ".."),
            "runtime publication is not local")
    check_root(source, executable=True)
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    with directory(target.parent) as fd:
        before = os.stat(source.name, dir_fd=fd, follow_symlinks=False)
        require(stat.S_ISDIR(before.st_mode) and before.st_dev == os.fstat(fd).st_dev,
                "foreign staging mount")
        if rename(fd, os.fsencode(source.name), fd, os.fsencode(target.name), 1) != 0:
            code = ctypes.get_errno()
            raise OSError(code, os.strerror(code))
        os.fsync(fd)
        require(os.path.samestat(before, os.stat(target.name, dir_fd=fd, follow_symlinks=False)),
                "wrong published directory")


def copy_file(source: Path, destination: Path, expected: dict, executable: bool) -> None:
    before = regular(source)
    expected_mode = 0o700 if executable else 0o600
    require(before.st_uid == os.geteuid() and before.st_size == expected["bytes"]
            and stat.S_IMODE(before.st_mode) == expected_mode, "installed file changed")
    with directory(destination.parent) as parent:
        fd = os.open(source, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW)
        with os.fdopen(fd, "rb") as src:
            require(os.path.samestat(os.fstat(src.fileno()), before)
                    and "security.capability" not in os.listxattr(src.fileno()), "replaced installed file")
            flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_CLOEXEC | os.O_NOFOLLOW
            new = os.open(destination.name, flags, 0o600, dir_fd=parent)
            with os.fdopen(new, "wb") as out:
                sha = hashlib.sha256()
                while chunk := src.read(1024 * 1024):
                    require(out.tell() + len(chunk) <= before.st_size, "installed object grew")
                    sha.update(chunk)
                    out.write(chunk)
                require(sha.hexdigest() == expected["sha256"] and out.tell() == before.st_size,
                        "runtime copy differs from inventory")
                after = regular(source)
                require(os.path.samestat(after, before) and after.st_ctime_ns == before.st_ctime_ns,
                        "changed installed object")
                out.flush()
                os.fchmod(out.fileno(), 0o500 if executable else 0o400)
                os.fsync(out.fileno())
                require(os.path.samestat(regular(destination), os.fstat(out.fileno())),
                        "published object changed")


def budget(root: Path, files: dict, limit: int | None = None) -> int:
    minimum = sum(value["bytes"] for value in files.values())
    check_root(root, executable=True, needed=minimum)
    check_writable(os.statvfs(root).f_flag)
    require(limit is None or limit >= minimum, "runtime quota too small")
    return minimum
