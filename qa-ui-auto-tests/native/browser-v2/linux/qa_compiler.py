"""Optional, pinned offline GCC 14.2 C++ toolchain for the Linux QA build only."""
from __future__ import annotations

import os
from pathlib import Path
import stat

from distribution import digest, index_hash, require

# Extract the five Ubuntu 24.04 amd64 packages listed in the accompanying
# runbook together. Bind the compiler, C++ headers, specs, libs and symlinks,
# not only g++'s version string. Never install files in the system prefix.
PIN = "1718c3de968fd672e0c9f218849f502aaad736e2610f4354ba32b07d940bd60a"
DRIVER = "usr/bin/x86_64-linux-gnu-g++-14"
SYSTEM = "/usr/bin/g++-14"
BUNDLE = os.environ.get("TAOMNI_QA_CEF_GCC14_ROOT")


def inventory(root: Path) -> str:
    require(root.is_absolute() and root == root.resolve(strict=True) and root.is_dir()
            and root.stat().st_uid == os.geteuid() and root.stat().st_mode & 0o7777 == 0o700,
            "compiler root must be a private, real directory")
    rows = {}
    for path in root.rglob("*"):
        info = path.lstat()
        name = path.relative_to(root).as_posix()
        require(len(rows) < 1123 and info.st_uid == os.geteuid(), "unexpected compiler tree")
        if stat.S_ISLNK(info.st_mode):
            rows[name] = ["link", os.readlink(path)]
            continue
        require(not info.st_mode & 0o6022, "untrusted compiler permissions")
        if stat.S_ISDIR(info.st_mode):
            rows[name] = ["dir"]
        else:
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size < 64 * 1024**2,
                    "unexpected compiler file")
            rows[name] = ["file", digest(path)]
    return index_hash(rows)


def compiler(root: str | None) -> str:
    if root is None:
        return SYSTEM
    directory = Path(root)
    require(inventory(directory) == PIN, "unrecognized QA toolchain")
    return str(directory / DRIVER)


def identifier(command: str) -> str:
    return SYSTEM if command == SYSTEM else "$GCC14/" + DRIVER
