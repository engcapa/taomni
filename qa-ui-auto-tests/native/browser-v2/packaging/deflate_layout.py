"""Independent inspection of the private Rust deflate handoff. Never extract archive paths."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import stat
import sys
import zipfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "linux"))

from distribution import canonical, digest, regular, require
from runtime_image import EXECUTABLES
from signed_package import NEXT, VERSION, manifest


def expected(candidate, version):
    meta = {"module.json": canonical(manifest(version)), "qa-inventory.json": canonical(candidate.record)}
    expected = {"runtime/" + name: (row["bytes"], row["sha256"]) for name, row in candidate.files.items()}
    expected.update({name: (len(data), hashlib.sha256(data).hexdigest()) for name, data in meta.items()})
    sums = "".join(f"{sha}  {key}\n" for key, (_, sha) in sorted(expected.items())).encode("ascii")
    return expected, sums


def validate_directory(entries, sizes, sums_size):
    """Reject aliases, unexpected modes and an unsafe size before opening an entry."""
    require([f.filename for f in entries] == [*sorted(sizes), "SHA256SUMS"], "wrong ordered ZIP contents")
    executable = {"runtime/" + name for name in EXECUTABLES}
    require(executable <= sizes.keys(), "missing host or client")
    for entry in entries:
        name = entry.filename
        sums = name == "SHA256SUMS"
        mode = stat.S_IFREG | (0o755 if name in executable else 0o644)
        require(name == entry.orig_filename and entry.create_system == 3 and not entry.flag_bits & 1
                and (entry.external_attr >> 16) == mode, "wrong ZIP type or mode")
        require(sums or entry.compress_type == zipfile.ZIP_DEFLATED, "missing Rust deflate")
        require(entry.file_size == (sums_size if sums else sizes[name][0]) and entry.compress_size > 0
                and (entry.file_size <= 1024**2 or entry.file_size // entry.compress_size <= 1000),
                "wrong declared size or compression ratio")


def inspect(path, candidate, version):
    require(version in (VERSION, NEXT), "wrong version")
    sizes, sums = expected(candidate, version)
    before = regular(path)
    require(before.st_uid == os.getuid() != 0 and before.st_size > 0 and not before.st_mode & 0o022,
            "unsafe ZIP handoff")
    with zipfile.ZipFile(path, "r") as package:
        entries = package.infolist()
        validate_directory(entries, sizes, len(sums))
        require(package.read("SHA256SUMS") == sums, "changed checksum list")
        for entry in entries[:-1]:
            with package.open(entry) as stream:
                require(hashlib.file_digest(stream, "sha256").hexdigest() == sizes[entry.filename][1],
                        "changed ZIP contents")
    sha = digest(path)
    after = regular(path)
    require(os.path.samestat(before, after) and before.st_ctime_ns == after.st_ctime_ns
            and before.st_size == after.st_size, "ZIP changed during inspection")
    return {"version": version, "bytes": after.st_size, "sha256": sha,
            "files": len(entries), "uncompressed": sum(f.file_size for f in entries),
            "programs": sorted(EXECUTABLES)}
