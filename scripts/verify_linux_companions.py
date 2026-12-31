"""Inspect the Linux companion and Core payloads without executing them."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile

from check_linux_module_abi import BASELINE, glibc_requirements, supports

NAMES = ("taomni", "taomni-cli")
TARGETS = {"usr/bin/" + name: name for name in NAMES}
FORMATS = {"deb": "deb", "rpm": "rpm", "appimage": "squashfs-root"}
ARCH = {62: "x86_64", 183: "aarch64"}
MAX_FILE = {"taomni": 512 * 1024**2, "taomni-cli": 256 * 1024**2}


def regular(name, size, mode):
    if not 0 < size <= MAX_FILE[name] or mode & 0o7777 != 0o755:
        raise ValueError(f"Invalid size or executable mode for {name}")


def member_name(name):
    if not name or any(ord(ch) < 32 or ord(ch) == 127 for ch in name):
        raise ValueError("Invalid package entry")
    if name in (".", "./"):
        return "."
    if name.startswith("./"):
        name = name[2:]
    if any(part in ("", ".", "..") for part in name.split("/")):
        raise ValueError("Ambiguous package path")
    return name


def read_members(stream, write):
    """Accept only unambiguous installer paths and regular executable payloads."""
    found = set()
    listing = []
    with tarfile.open(mode="r|", fileobj=stream) as archive:
        for entry in archive:
            name = member_name(entry.name)
            listing.append(name)
            if name in (".", "usr", "usr/bin") and not entry.isdir():
                raise ValueError("Executable directory is not a directory")
            if name.rsplit("/", 1)[-1] in NAMES and name not in TARGETS and not entry.isdir():
                raise ValueError("Unexpected second executable location")
            if name not in TARGETS:
                continue
            if name in found or not entry.isfile() or entry.linkname or entry.issparse():
                raise ValueError(f"Ambiguous executable in archive: {name}")
            found.add(name)
            leaf = TARGETS[name]
            regular(leaf, entry.size, entry.mode)
            with archive.extractfile(entry) as body:
                write(leaf, entry, body)
    # Streaming conversion may have block padding after the tar end marker.
    while stream.read(1024 * 1024):
        pass
    if found != set(TARGETS):
        raise ValueError("Incomplete executable pair")
    return listing


def extract(stream, root):
    """Copy exactly two regular members. No archive-controlled path is opened."""
    binary = root / "usr/bin"
    binary.mkdir(parents=True)

    def write(leaf, entry, body):
        target = binary / leaf
        with target.open("xb") as output:
            shutil.copyfileobj(body, output, 1024 * 1024)
        if target.stat().st_size != entry.size:
            raise ValueError("Truncated installer payload")
        target.chmod(entry.mode & 0o777)

    return read_members(stream, write)


def stamp(path):
    attrs = path.lstat()
    if not stat.S_ISREG(attrs.st_mode):
        raise ValueError("Release input must be a regular file")
    return attrs.st_dev, attrs.st_ino, attrs.st_size, attrs.st_ctime_ns


def sha(path):
    value = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def architecture(header):
    if len(header) != 64 or header[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("Expected a 64-bit little-endian ELF")
    kind, machine = struct.unpack_from("<HH", header, 16)
    if kind not in (2, 3) or machine not in ARCH:
        raise ValueError("Expected a supported Linux executable")
    return ARCH[machine]


def glibc_ceiling(readelf, ceiling):
    if not re.fullmatch(r"\d+\.\d+(?:\.\d+)?", ceiling):
        raise ValueError("Invalid glibc baseline")
    limit = tuple(map(int, ceiling.split(".")))
    needs = glibc_requirements(readelf)
    if limit > BASELINE or not needs or not all(map(supports, needs)):
        raise ValueError("Missing or unsupported glibc version requirements")
    newest = max(tuple(map(int, value[6:].split("."))) for value in needs)
    if newest > limit:
        raise ValueError(f"Executable exceeds glibc baseline {ceiling}")
    return ".".join(map(str, newest))


def measure(path, name, ceiling, *, staged=False):
    original = stamp(path)
    attrs = path.lstat()
    # Cargo can hardlink a staged binary from target/release/deps.
    if not stat.S_ISREG(attrs.st_mode) or (not staged and attrs.st_nlink != 1):
        raise ValueError(f"Expected one regular executable {name}")
    regular(name, attrs.st_size, attrs.st_mode)
    with path.open("rb") as f:
        arch = architecture(f.read(64))
    needs = subprocess.check_output(
        ["readelf", "--wide", "--version-info", path], text=True, env={**os.environ, "LC_ALL": "C"}
    )
    result = {
        "arch": arch, "bytes": attrs.st_size, "mode": oct(attrs.st_mode & 0o777),
        "sha256": sha(path), "maxGlibc": glibc_ceiling(needs, ceiling),
    }
    with tempfile.TemporaryDirectory(prefix="taomni-sections-") as folder:
        for section in ("text", "rodata"):
            output = Path(folder) / section
            subprocess.run([
                "objcopy", "--only-section", "." + section, "-O", "binary", path, output
            ], check=True)
            if not output.is_file() or not 0 < output.stat().st_size <= attrs.st_size:
                raise ValueError(f"Missing {section} in {name}")
            result[section + "Sha256"] = sha(output)
    if stamp(path) != original:
        raise ValueError("Executable was replaced while checking the package")
    return result


def verify_pair(packages, staged):
    if set(packages) != set(FORMATS) or set(staged) != set(NAMES):
        raise ValueError("Missing package or build")
    for fmt, pair in packages.items():
        if set(pair) != set(NAMES):
            raise ValueError(f"Missing executables in {fmt}")
        for name in NAMES:
            built = staged[name]
            current = pair[name]
            if built["arch"] != staged["taomni"]["arch"]:
                raise ValueError("Mismatched Core and CLI build architectures")
            # linuxdeploy may adjust the AppImage dynamic search path or strip
            # symbols. Record its full digest independently of its code identity.
            for key in ("arch", "textSha256", "rodataSha256"):
                if current[key] != built[key]:
                    raise ValueError(f"{fmt} {name} differs from the build in {key}")
            if fmt != "appimage" and current["sha256"] != built["sha256"]:
                raise ValueError(f"{fmt} {name} differs from the original build bytes")


def build_version(manifest, override):
    config = json.loads(override or "{}")
    version = config.get("version", manifest["version"])
    if not isinstance(version, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.+-]+)?", version):
        raise ValueError("Invalid release version")
    return version


def receipt(work, repo, assets, ceiling, source):
    if source is not None and not re.fullmatch("[a-f0-9]{40}", source):
        raise ValueError("Invalid build commit")
    if set(assets) != set(FORMATS):
        raise ValueError("Incomplete installer inventory")
    inputs = {asset: stamp(asset) for asset in assets.values()}
    if len(inputs) != len(FORMATS):
        raise ValueError("Installer paths must be distinct")
    packages = {}
    for fmt, directory in FORMATS.items():
        root = work / directory
        for parent in [root, root / "usr", root / "usr/bin"]:
            if not stat.S_ISDIR(parent.lstat().st_mode):
                raise ValueError("Executable directory was redirected")
        packages[fmt] = {
            name: measure(root / "usr/bin" / name, name, ceiling)
            for name in NAMES
        }
    core = repo / "src-tauri/target/release/taomni"
    desktop = measure(core, "taomni", ceiling, staged=True)
    triple = desktop["arch"] + "-unknown-linux-gnu"
    staged = {
        "taomni": desktop,
        "taomni-cli": measure(repo / "src-tauri/binaries" / ("taomni-cli-" + triple), "taomni-cli", ceiling, staged=True),
    }
    verify_pair(packages, staged)
    record = {
        "schema": "taomni.linux.companion.v1",
        "sourceSha": source,
        "target": triple,
        "coreVersion": build_version(
            json.loads((repo / "package.json").read_text(encoding="utf-8")),
            os.environ.get("TAURI_RELEASE_CONFIG"),
        ),
        "runnerImage": os.environ.get("ImageVersion"),
        "staged": staged,
        "packages": {
            fmt: {"file": asset.name, "sha256": sha(asset), "programs": packages[fmt]}
            for fmt, asset in assets.items()
        },
    }
    if any(stamp(asset) != original for asset, original in inputs.items()):
        raise ValueError("Installer changed while generating the receipt")
    return record


def main():
    parser = argparse.ArgumentParser()
    command = parser.add_subparsers(dest="action", required=True)
    stream = command.add_parser("extract")
    stream.add_argument("dest", type=Path)
    final = command.add_parser("verify")
    final.add_argument("work", type=Path)
    final.add_argument("--repo", type=Path, required=True)
    for fmt in FORMATS:
        final.add_argument("--" + fmt, type=Path, required=True)
    final.add_argument("--receipt", type=Path)
    options = parser.parse_args()
    if options.action == "extract":
        for entry in extract(sys.stdin.buffer, options.dest):
            print(entry)
        return
    record = receipt(
        options.work, options.repo, {fmt: getattr(options, fmt) for fmt in FORMATS},
        os.environ.get("TAOMNI_GLIBC_BASELINE", "2.35"), os.environ.get("GITHUB_SHA"),
    )
    for fmt, package in record["packages"].items():
        for name, payload in package["programs"].items():
            print(fmt, name, payload["sha256"], "max GLIBC", payload["maxGlibc"])
    if options.receipt:
        if not record["sourceSha"]:
            raise ValueError("Retained build evidence requires a source commit")
        with options.receipt.open("x", encoding="utf-8") as output:
            json.dump(record, output, indent=2, sort_keys=True)
            output.write("\n")


if __name__ == "__main__":
    main()
