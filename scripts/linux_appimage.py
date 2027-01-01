"""Repack a Linux core AppImage with XZ; preserve its runtime and every payload byte."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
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


def liblzma_version(build_identity: str) -> str:
    match = re.search(r"^xz-(\d+\.\d+\.\d+)-r\d+$", build_identity, re.MULTILINE)
    if match is None:
        raise ValueError("Runtime build identity does not record the liblzma version")
    return match.group(1)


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


def verify_runtime(image: Path, expected: dict, directory: Path) -> dict:
    """Exercise the embedded decoder before accepting or signing new bytes."""
    directory.mkdir()
    subprocess.run([str(image), "--appimage-extract"], cwd=directory, check=True,
                   capture_output=True, timeout=120,
                   env={"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "LC_ALL": "C"})
    actual = inventory(directory / "squashfs-root")
    # Upstream's extract command creates directory permissions itself. The
    # independent SquashFS comparison checks their preserved on-disk modes.
    def extracted_entries(entries: dict) -> dict:
        return {name: ({key: value for key, value in entry.items() if key != "mode"}
                       if entry["kind"] == "directory" else entry)
                for name, entry in entries.items()}
    if extracted_entries(actual) != extracted_entries(expected):
        raise ValueError("Embedded runtime could not reproduce the complete AppImage payload")
    return {"exitCode": 0, "entries": len(actual), "payloadVerified": True}


def repack(image: Path, *, limit: int = LIMIT_BYTES, runtime: Path | None = None,
           documentation: dict[str, bytes] | None = None) -> dict:
    image = image.absolute()
    if image.is_symlink() or not image.is_file() or limit <= 0:
        raise ValueError("Expected an ordinary AppImage and positive size limit")
    offset = squashfs_offset(image)
    before_bytes = image.stat().st_size
    before_hash = digest(image)
    mode = stat.S_IMODE(image.stat().st_mode)
    runtime_bytes = None
    if runtime is not None:
        if runtime.is_symlink() or not runtime.is_file():
            raise ValueError("Expected an ordinary verified AppImage runtime")
        runtime_bytes = runtime.read_bytes()
        if (not runtime_bytes.startswith(b"\x7fELF") or runtime_bytes[8:11] != b"AI\x02"
                or runtime_bytes[18:20] != {"x86_64": b"\x3e\x00", "aarch64": b"\xb7\x00"}[platform.machine()]):
            raise ValueError("Expected a native type-2 AppImage runtime")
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
        if documentation:
            for name, contents in documentation.items():
                target = original / "usr/share/doc/taomni-appimage-runtime" / name
                if (Path(name).name != name or target.exists()
                        or not target.resolve().is_relative_to(original.resolve())):
                    raise ValueError("Runtime documentation would replace an existing payload entry")
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(contents)
                target.chmod(0o644)
            documented = inventory(original)
            if any(documented.get(name) != entry for name, entry in expected.items()):
                raise ValueError("Runtime documentation changed an original payload entry")
            expected = documented
        subprocess.run(["mksquashfs", str(original), str(payload), "-noappend", "-comp", "xz",
                        "-b", "1048576", "-all-root", "-processors", "2", "-no-progress"], check=True)
        with image.open("rb") as source, candidate.open("wb") as output:
            if runtime_bytes is not None:
                output.write(runtime_bytes)
            remaining = 0 if runtime_bytes is not None else offset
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
        runtime_size = len(runtime_bytes) if runtime_bytes is not None else offset
        if squashfs_offset(candidate) != runtime_size:
            raise ValueError("Repacked AppImage changed its runtime boundary")
        subprocess.run(["unsquashfs", "-processors", "2", "-no-progress", "-o", str(runtime_size),
                        "-d", str(checked), str(candidate)], check=True)
        if inventory(checked) != expected:
            raise ValueError("Repacked core file bytes, modes or symlink targets changed")
        runtime_check = verify_runtime(candidate, expected, work / "runtime-check") if runtime is not None else None
        record = {"schema": "taomni.appimage-repack.v1", "file": image.name,
                  "beforeBytes": before_bytes, "beforeSha256": before_hash,
                  "bytes": candidate.stat().st_size, "sha256": digest(candidate), "limitBytes": limit,
                  "runtimeBytes": runtime_size, "compression": "xz", "blockBytes": 1048576,
                  "payloadEntries": len(expected), "payloadUnchanged": True,
                  "payloadInventorySha256": hashlib.sha256(json.dumps(expected, sort_keys=True).encode()).hexdigest()}
        if runtime_bytes is not None:
            record.update(runtimeSha256=hashlib.sha256(runtime_bytes).hexdigest(), runtimeExtraction=runtime_check)
        if documentation:
            record["runtimeDocumentation"] = sorted(documentation)
        os.replace(candidate, image)
        return record


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--runtime", required=True, type=Path)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument("--source-sha", required=True)
    args = parser.parse_args()
    if len(args.source_sha) != 40 or any(c not in "0123456789abcdef" for c in args.source_sha):
        parser.error("--source-sha must be a full commit")
    identity = {"sourceSha": args.source_sha, "runnerImage": os.environ.get("ImageOS"),
                "runnerImageVersion": os.environ.get("ImageVersion")}
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    try:
        runtime_directory = args.runtime.parent
        runtime_build = {
            "sourceSha": (runtime_directory / "source-sha.txt").read_text().strip(),
            "sourceArchiveSha256": (runtime_directory / "source-archive-sha256.txt").read_text().strip(),
            "buildIdentitySha256": digest(runtime_directory / "build-identity.txt"),
        }
        documentation = {name: (runtime_directory / name).read_bytes() for name in (
            "LICENSE", "build-identity.txt", "source-sha.txt", "source-archive-sha256.txt")}
        liblzma = liblzma_version(documentation["build-identity.txt"].decode("utf-8"))
        documentation["SOURCE.md"] = ("AppImage/type2-runtime, MIT and the upstream library terms in LICENSE.\n"
            "Source: https://github.com/AppImage/type2-runtime/commit/" + runtime_build["sourceSha"] + "\n"
            "Taomni enables static liblzma in the unmodified upstream SquashFUSE decoder.\n"
            f"liblzma {liblzma}, 0BSD: https://github.com/tukaani-project/xz/tree/v{liblzma}\n"
            "Build recipe: scripts/appimage-runtime/ in the matching Taomni source.\n").encode()
        record = dict(repack(args.image, runtime=args.runtime, documentation=documentation),
                      status="passed", runtimeBuild=runtime_build, **identity)
    except (ValueError, OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        record = dict(schema="taomni.appimage-repack.v1", status="failed", error=str(error),
                      limitBytes=LIMIT_BYTES, **identity)
        diagnostic = getattr(error, "stderr", None)
        if diagnostic:
            record["runtimeError"] = diagnostic.decode("utf-8", errors="replace")[:8000]
        args.receipt.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
        raise
    args.receipt.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(record))


if __name__ == "__main__":
    main()
