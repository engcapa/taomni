"""Admission of the Linux QA runtime. Inspect ELF metadata without loading code."""
from __future__ import annotations

import os
from pathlib import Path
import platform
import re
import stat
import struct
import subprocess

from distribution import LIBRARIES, regular, require


CLIENT = "taomni_cef_qa"
HOST = "taomni_cef_host_qa"
EXECUTABLES = (CLIENT, HOST)
IMAGES = (*EXECUTABLES, *LIBRARIES)
LOADER = "/lib64/ld-linux-x86-64.so.2"
SYSTEM = Path("/usr/lib/x86_64-linux-gnu")


def check_root(root: Path, *, executable: bool, needed: int = 0) -> None:
    info = root.lstat()
    require(root.resolve() == root and stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid()
            and not info.st_mode & 0o077, "private owner-only directory required")
    mount = os.statvfs(root)
    require(not executable or not mount.f_flag & os.ST_NOEXEC, "runtime mount is noexec")
    require(0 <= needed <= mount.f_bavail * mount.f_frsize, "insufficient space")


def check_machine(path: Path) -> None:
    regular(path)
    with path.open("rb") as image:
        header = image.read(64)
    require(len(header) == 64 and header[:7] == b"\x7fELF\x02\x01\x01"
            and struct.unpack_from("<HHI", header, 16) == (3, 62, 1),
            f"not an x86-64 ELF shared object or PIE: {path.name}")


def _system_library(name: str) -> None:
    require(bool(re.fullmatch(r"[A-Za-z0-9_.+-]+\.so(?:\.[0-9]+)*", name)),
            "unexpected dynamic dependency")
    target = (SYSTEM / name).resolve(strict=True)
    metadata = target.stat()
    require(target.is_relative_to(SYSTEM) and stat.S_ISREG(metadata.st_mode)
            and metadata.st_uid == 0 and not metadata.st_mode & 0o022, "untrusted system dependency")


def _version(text: str) -> tuple[int, ...]:
    return tuple(map(int, text.split(".")))


def inspect_image(path: Path) -> dict:
    require(path.name in IMAGES and platform.machine() == "x86_64"
            and platform.system() == "Linux", "unexpected image or platform")
    check_machine(path)
    result = subprocess.run(
        ["/usr/bin/readelf", "-W", "-l", "-d", "-V", str(path)],
        text=True, encoding="utf-8", capture_output=True, check=True,
        timeout=60, env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"},
    )
    table = result.stdout
    require(not result.stderr and "(TEXTREL)" not in table and "GNU_RELRO" in table
            and re.search(r"GNU_STACK\b[^\n]*\sRW\s+0(?:x[0-9a-f]+)?\s*$", table, re.MULTILINE), "ELF protections missing")
    needed = sorted(re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", table))
    require(needed and len(needed) == len(set(needed)), "missing or duplicate dependency")
    require(("libcef.so" in needed) == (path.name == CLIENT), "unexpected CEF link")
    for name in needed:
        if name != "libcef.so":
            _system_library(name)
    origins = re.findall(r"\((?:RPATH|RUNPATH)\).*?\[([^\]]*)\]", table)
    require("(RPATH)" not in table and origins == (
        ["$ORIGIN"] if path.name in (CLIENT, "libcef.so") else []), "untrusted library search path")
    interpreters = re.findall(r"\[Requesting program interpreter: ([^\]]+)\]", table)
    require(interpreters == ([LOADER] if path.name in EXECUTABLES else []), "unexpected ELF loader")
    if path.name in LIBRARIES:
        require(re.findall(r"\(SONAME\).*?\[([^\]]+)\]", table) == [path.name], "unexpected SONAME")
    else:
        require("BIND_NOW" in table and re.search(r"\(FLAGS_1\).*?\bPIE\b", table),
                "missing PIE or immediate binding")
    glibc = re.findall(r"Name: GLIBC_(\d+(?:\.\d+)+)\b", table)
    floor = max(glibc, key=_version)
    host = os.confstr("CS_GNU_LIBC_VERSION")
    require(host.startswith("glibc ") and _version(host.split()[1]) >= _version(floor),
            "glibc too old for selected runtime")
    return {"elf": "ELF64-le-x86_64", "glibc": floor, "needed": needed, "runpath": origins}


def inspect_runtime(root: Path) -> dict:
    result = {name: inspect_image(root / name) for name in IMAGES}
    for name in EXECUTABLES:
        require(os.access(root / name, os.X_OK), "entry lacks execute permission")
    return result
