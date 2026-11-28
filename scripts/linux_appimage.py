"""Repack a Linux core AppImage with XZ; preserve its runtime and every payload byte."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import tempfile

LIMIT_BYTES = 100_000_000
SUPERBLOCK = struct.Struct("<5I6H8Q")


def digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def squashfs_offset(image: Path) -> int:
    with image.open("rb") as stream:
        prefix = stream.read(32 * 1024 * 1024)
    if not prefix.startswith(b"\x7fELF"):
        raise ValueError("Expected an ELF AppImage runtime")
    size = image.stat().st_size
    candidates = []
    start = 0
    while True:
        offset = prefix.find(b"hsqs", start)
        if offset < 0:
            break
        start = offset + 4
        if offset + SUPERBLOCK.size > len(prefix):
            continue
        header = SUPERBLOCK.unpack_from(prefix, offset)
        block = header[3]
        if (header[9:11] == (4, 0) and 1 <= header[5] <= 6
                and 4096 <= block <= 1048576 and block & (block - 1) == 0
                and SUPERBLOCK.size <= header[12] <= size - offset):
            candidates.append(offset)
    if len(candidates) != 1:
        raise ValueError("Expected one bounded SquashFS v4 payload")
    return candidates[0]


def inventory(root: Path) -> dict:
    entries = {}
    for path in sorted(root.rglob("*")):
        name = path.relative_to(root).as_posix()
        info = path.lstat()
        entry = {"mode": stat.S_IMODE(info.st_mode)}
        if stat.S_ISLNK(info.st_mode):
            entry.update(kind="symlink", target=os.readlink(path))
        elif stat.S_ISDIR(info.st_mode):
            entry.update(kind="directory")
        elif stat.S_ISREG(info.st_mode):
            entry.update(kind="file", bytes=info.st_size, sha256=digest(path))
        else:
            raise ValueError(f"Unsupported packaged entry: {name}")
        entries[name] = entry
    return entries


def repack(image: Path, *, limit: int = LIMIT_BYTES) -> dict:
    image = image.absolute()
    if image.is_symlink() or not image.is_file() or limit <= 0:
        raise ValueError("Expected an ordinary AppImage and positive size limit")
    offset = squashfs_offset(image)
    before_bytes = image.stat().st_size
    before_hash = digest(image)
    mode = stat.S_IMODE(image.stat().st_mode)
    with tempfile.TemporaryDirectory(prefix="taomni-appimage-", dir=image.parent) as directory:
        work = Path(directory)
        original = work / "original"
        checked = work / "checked"
        payload = work / "payload.squashfs"
        candidate = work / image.name
        subprocess.run(["unsquashfs", "-processors", "2", "-no-progress", "-o", str(offset),
                        "-d", str(original), str(image)], check=True)
        expected = inventory(original)
        if "usr/bin/taomni" not in expected:
            raise ValueError("Core AppImage is missing usr/bin/taomni")
        subprocess.run(["mksquashfs", str(original), str(payload), "-noappend", "-comp", "xz",
                        "-b", "1048576", "-all-root", "-processors", "2", "-no-progress"], check=True)
        with image.open("rb") as source, candidate.open("wb") as output:
            remaining = offset
            while remaining:
                block = source.read(min(1024 * 1024, remaining))
                if not block:
                    raise ValueError("Truncated AppImage runtime")
                output.write(block)
                remaining -= len(block)
            with payload.open("rb") as compressed:
                shutil.copyfileobj(compressed, output)
            output.flush()
            os.fsync(output.fileno())
        candidate.chmod(mode)
        if candidate.stat().st_size > limit:
            raise ValueError(f"Core AppImage is {candidate.stat().st_size} bytes; limit is {limit}")
        if squashfs_offset(candidate) != offset:
            raise ValueError("Repacked AppImage changed its runtime boundary")
        subprocess.run(["unsquashfs", "-processors", "2", "-no-progress", "-o", str(offset),
                        "-d", str(checked), str(candidate)], check=True)
        if inventory(checked) != expected:
            raise ValueError("Repacked core file bytes, modes or symlink targets changed")
        record = {"schema": "taomni.appimage-repack.v1", "file": image.name,
                  "beforeBytes": before_bytes, "beforeSha256": before_hash,
                  "bytes": candidate.stat().st_size, "sha256": digest(candidate), "limitBytes": limit,
                  "runtimeBytes": offset, "compression": "xz", "blockBytes": 1048576,
                  "payloadEntries": len(expected), "payloadUnchanged": True,
                  "payloadInventorySha256": hashlib.sha256(json.dumps(expected, sort_keys=True).encode()).hexdigest()}
        os.replace(candidate, image)
        return record


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument("--source-sha", required=True)
    args = parser.parse_args()
    if len(args.source_sha) != 40 or any(c not in "0123456789abcdef" for c in args.source_sha):
        parser.error("--source-sha must be a full commit")
    identity = {"sourceSha": args.source_sha, "runnerImage": os.environ.get("ImageOS"),
                "runnerImageVersion": os.environ.get("ImageVersion")}
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    try:
        record = dict(repack(args.image), status="passed", **identity)
    except (ValueError, subprocess.CalledProcessError) as error:
        record = dict(schema="taomni.appimage-repack.v1", status="failed", error=str(error),
                      limitBytes=LIMIT_BYTES, **identity)
        args.receipt.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
        raise
    args.receipt.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(record))


if __name__ == "__main__":
    main()
