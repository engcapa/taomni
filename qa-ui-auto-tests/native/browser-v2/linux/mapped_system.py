"""File-backed Linux executable mappings within one isolated QA role sample.

The observer examines the trusted read-only Debian tree and the kernel's
mapping metadata. No application memory, argument or arbitrary path is copied.
"""

from __future__ import annotations

from collections import Counter
import hashlib
import os
from pathlib import Path
import re
import stat


ROOT = Path("/usr/lib/x86_64-linux-gnu")
ANCHORS = {"ld-linux-x86-64.so.2", "libc.so.6"}
NAME = re.compile(r"[A-Za-z0-9_+-][A-Za-z0-9_.+-]*\.so(?:\.[0-9]+)*")
DEVICE = re.compile(r"[0-9a-f]+:[0-9a-f]+")
HASH = re.compile(r"[0-9a-f]{64}")
MAX_FILES = 512
MAX_SIZE = 512 * 1024 * 1024
# Same two receiver objects as the reviewed candidate. The isolated observer
# runs without access to the SDK, candidate inventory or a compiler.
GRAPHICS = {
    "libEGL.so.1.1.0": (88_544, "f4b60a4618fbf760f395f64dfd53320446ba1011151a80e411742b3232b194e6"),
    "libGL.so.1.7.0": (542_880, "b01915dfedf03be4710d3184bc62a3364880fc950043742fd5e07659b409ef1e"),
}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def metadata(info):
    require(stat.S_ISREG(info.st_mode) and not info.st_mode & 0o022 and 20 <= info.st_size <= MAX_SIZE,
            "unexpected-system-image")
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def fingerprint(path: Path, expected: tuple) -> dict:
    # Use a single opened file for the header, size and digest. An inner
    # user namespace may map the root UID to nobody. Ownership is checked
    # against the original filesystem by the separate outer package audit.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        require(metadata(os.fstat(fd)) == expected, "changed-system-image")
        header = stream.read(20)
        require(header[:7] == b"\x7fELF\x02\x01\x01" and header[16:] == b"\x03\x00\x3e\x00",
                "wrong-system-elf")
        digest = hashlib.sha256(header)
        while block := stream.read(256 * 1024):
            digest.update(block)
        require(stream.tell() == expected[2] and metadata(os.fstat(fd)) == expected
                and metadata(path.lstat()) == expected, "changed-system-image")
    return {
        "major": os.major(expected[0]), "minor": os.minor(expected[0]),
        "inode": expected[1], "bytes": expected[2], "sha256": digest.hexdigest(),
    }


# Fixed labels only. A location or a familiar filename does not establish
# ownership. Rejected paths must never be opened, resolved or copied out.
MODULE_HINTS = {
    "gio/modules/libdconfsettings.so": "gio-settings",
    "gio/modules/libgiognutls.so": "gio-tls",
    "gio/modules/libgiolibproxy.so": "gio-proxy",
    "gio/modules/libgiognomeproxy.so": "gio-proxy",
    "gio/modules/libgvfsdbus.so": "gio-vfs",
}
DIRECTORY_HINTS = {
    "gconv": "conversion", "gio": "gio-other", "dri": "graphics", "pkcs11": "pkcs11",
    "gtk-3.0": "gtk", "gdk-pixbuf-2.0": "pixbuf", "ossl-modules": "openssl",
}


def rejected_location(name: str) -> str:
    if not name:
        return "unnamed-file"
    if name.startswith(("/memfd:", "memfd:")):
        return "memfd"
    if name.endswith(" (deleted)"):
        return "deleted"
    path = Path(name)
    if str(path) != name or ".." in path.parts or not path.is_absolute():
        return "unclassified"
    if path.is_relative_to("/dev/shm"):
        return "shared-memory"
    if not path.is_relative_to(ROOT):
        return "other-system" if path.is_relative_to("/usr") else "outside-system"
    relative = path.relative_to(ROOT)
    if len(relative.parts) < 2:
        return "unreviewed-name"
    return MODULE_HINTS.get(relative.as_posix(), DIRECTORY_HINTS.get(relative.parts[0], "nested-system"))


class Inventory:
    """Hash a shared object once per snapshot and check every observed inode."""

    def __init__(self):
        self.files = {}

    def record(self, path: Path, fields: list[str]) -> None:
        require(fields[1] == "r-xp" and DEVICE.fullmatch(fields[3]) and fields[4].isdecimal(),
                "invalid-system-mapping")
        info = path.lstat()
        key = metadata(info)
        require(tuple(int(n, 16) for n in fields[3].split(":")) ==
                (os.major(info.st_dev), os.minor(info.st_dev))
                and info.st_ino == int(fields[4]) > 0, "stale-system-mapping")
        if path.name not in self.files:
            require(len(self.files) < MAX_FILES, "excess-system-images")
            self.files[path.name] = (key, fingerprint(path, key))
        require(key == self.files[path.name][0], "replaced-system-image")

    def inspect(self, entries: list[str], runtime=frozenset()) -> dict:
        found = set()
        refused = Counter()
        for line in entries:
            fields = line.split(maxsplit=5)
            if len(fields) < 2 or "x" not in fields[1]:
                continue
            if len(fields) != 6:
                # Ordinary anonymous mappings have no inode and no path.
                # A file-backed executable without its name stays unverified.
                if len(fields) != 5 or fields[4] != "0":
                    refused["unnamed-file"] += 1
                continue
            name = fields[5]
            if name in runtime or (name.startswith("[") and fields[4] == "0"):
                continue
            path = Path(name)
            if (path.parent != ROOT or str(path) != name or len(path.name) > 255
                    or not NAME.fullmatch(path.name) or path.name == "libcef.so"):
                refused[rejected_location(name)] += 1
                continue
            self.record(path, fields)
            found.add(path.name)
        result = {"systemImages": sorted(found), "otherExecutableFiles": sum(refused.values())}
        if refused:
            result["rejectedImageClasses"] = dict(refused)
        return result

    def used(self, rows: list[dict]) -> dict:
        # A failed observation cannot lend its files to a complete role.
        names = {name for row in rows for name in row["systemImages"]}
        return {name: self.files[name][1] for name in sorted(names)}


def check_sample(sample: dict, seen: dict) -> None:
    """Ordinary runs must have no executable mappings outside the system set."""
    for row in sample["roles"]:
        require(type(row["otherExecutableFiles"]) is int and row["otherExecutableFiles"] == 0
                and "rejectedImageClasses" not in row, "unexpected-executable-files")
    check_inventory(sample, seen)


def check_inventory(sample: dict, seen: dict) -> None:
    """Validate the system subset. Callers must separately check all other mappings."""
    files = sample["systemFiles"]
    require(type(files) is dict and 0 < len(files) <= MAX_FILES, "missing-system-images")
    used = set()
    for row in sample["roles"]:
        names = row["systemImages"]
        require(type(names) is list and ANCHORS.issubset(names) and names == sorted(set(names)), "unexpected-executable-files")
        used.update(names)
    require(used == set(files), "incorrect-system-image-coverage")
    for name, item in files.items():
        require(0 < len(name) <= 255 and NAME.fullmatch(name) and name != "libcef.so"
                and type(item) is dict and set(item) == {"major", "minor", "inode", "bytes", "sha256"}
                and all(type(item[k]) is int and item[k] >= 0 for k in ("major", "minor", "inode", "bytes"))
                and item["inode"] > 0 and 20 <= item["bytes"] <= MAX_SIZE and HASH.fullmatch(item["sha256"]),
                "invalid-system-image")
        require(seen.setdefault(name, item) == item, "system-image-churn")
    require(len(seen) <= MAX_FILES and len({(x["major"], x["minor"], x["inode"])
            for x in seen.values()}) == len(seen), "aliased-system-image")


def check_graphics(sample: dict) -> None:
    """Only the client process family may map the two declared graphics ABIs."""
    for row in sample["roles"]:
        found = {name for name in row["systemImages"] if name.startswith(("libEGL.so.", "libGL.so."))}
        expected = set() if row["role"] == "supervisor" else set(GRAPHICS)
        require(found == expected, "unexpected-graphics-images")
        for name in found:
            item = sample["systemFiles"][name]
            require((item["bytes"], item["sha256"]) == GRAPHICS[name], "different-graphics-image")


def consistent(samples: list[dict]) -> bool:
    seen = {}
    try:
        for sample in samples:
            check_sample(sample, seen)
            check_graphics(sample)
    except (KeyError, TypeError, ValueError):
        return False
    return bool(seen)
