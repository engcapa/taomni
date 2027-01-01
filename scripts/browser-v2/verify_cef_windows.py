"""Offline inventory of the Windows CEF PoC inputs. Never extracts or runs code.

Python 3.11+. A matching archive is input evidence only. Package signing,
Authenticode, catalog membership and effective sandboxing need separate checks.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import ntpath
from pathlib import Path, PureWindowsPath
import tarfile
import tomllib
from dataclasses import dataclass


VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
BINDING = "158.1.1+158.0.7"
PREFIX = f"cef_binary_{VERSION}_windows64"
NOTICES = {
    "LICENSE.txt": "2e69c36a7eaa4fa153426eab635c607ea0356cbc7a68a70f42a49e8ab8eb8106",
    "CREDITS.html": "91a11616a26abb8ad1ffc273e85661a1374c5e7fedc9821ae15af7e8f5ca907f",
}


@dataclass(frozen=True)
class Pin:
    filename: str
    size: int
    digest: str
    root: str
    upstream_sha1: str | None = None


PINS = {
    "cef": Pin(
        f"cef-{BINDING}.crate", 3922984,
        "cda3f0e9aeb51f330a523b065cb3d5cf393e71a8552b3699f4f617c19de3a9b1",
        f"cef-{BINDING}/",
    ),
    "cef-dll-sys": Pin(
        f"cef-dll-sys-{BINDING}.crate", 3010870,
        "0d2ef22ff483efebbb5eba85d75c56a5854d0ee75e58a68a37af94afc6a05f33",
        f"cef-dll-sys-{BINDING}/",
    ),
    "minimal": Pin(
        f"{PREFIX}_minimal.tar.bz2", 181219954,
        "023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af",
        f"{PREFIX}_minimal/",
        "2b5634cb982bdac9463a161e009240fcb2601726",
    ),
    "signed": Pin(
        f"{PREFIX}_signed.tar.xz", 145473732,
        "7f60fe3af9b22a252b314aa1da1172e89120a04236aaf2b7771aa0e155a936d6",
        "", "4fa981d4e0ca96554fa055845651cf75155a3bd1",
    ),
}


def require(condition: bool, detail: str) -> None:
    if not condition:
        raise ValueError(detail)


def reserved(component: str) -> bool:
    if hasattr(ntpath, "isreserved"):
        return ntpath.isreserved(component)
    return PureWindowsPath(component).is_reserved()


def relative(name: str, root: str) -> str:
    require(name.startswith(root), "unexpected archive root")
    path = name[len(root):]
    for component in path.split("/"):
        require(
            component not in ("", ".", "..")
            and not component.endswith((" ", "."))
            and not reserved(component)
            and not any(ord(c) < 32 or c in '<>:"\\|?*' for c in component),
            "unsafe Windows archive member",
        )
    return path


def inspect(directory: Path, pin: Pin) -> tuple[dict, dict]:
    """Hash compressed bytes before parsing. Limit file count and expansion."""
    path = directory / pin.filename
    require(path.is_file() and not path.is_symlink(), f"missing input {pin.filename}")
    inventory = {}
    metadata = {}
    seen = set()
    total = 0
    with path.open("rb") as source:
        require(source.seek(0, 2) == pin.size, "archive size mismatch")
        source.seek(0)
        require(hashlib.file_digest(source, "sha256").hexdigest() == pin.digest,
                "pinned SHA-256 mismatch")
        if pin.upstream_sha1:
            source.seek(0)
            require(hashlib.file_digest(source, "sha1").hexdigest() == pin.upstream_sha1,
                    "upstream SHA-1 mismatch")
        source.seek(0)
        with tarfile.open(fileobj=source, mode="r|*") as archive:
            for item in archive:
                if item.isdir() and pin.root and item.name == pin.root.rstrip("/"):
                    continue
                name = relative(item.name, pin.root)
                key = name.casefold()
                require(key not in seen, "duplicate Windows path")
                seen.add(key)
                require(len(seen) <= 10000, "member count limit")
                if item.isdir():
                    continue
                require(item.isfile() and not item.issparse(), "unexpected member type")
                total += item.size
                require(0 <= item.size and total <= 768 * 1024 * 1024, "expansion limit")
                data = archive.extractfile(item)
                require(data is not None, "missing member data")
                digest = hashlib.sha256()
                capture = name in ("Cargo.toml", "Cargo.lock", "cef_version.json", "README.txt")
                if capture:
                    require(item.size <= 1024 * 1024, "metadata size limit")
                    metadata[name] = bytearray()
                length = 0
                while chunk := data.read(1024 * 1024):
                    digest.update(chunk)
                    length += len(chunk)
                    if capture:
                        metadata[name].extend(chunk)
                require(length == item.size, "truncated member")
                inventory[name] = {"bytes": length, "sha256": digest.hexdigest()}
    return inventory, metadata


def check_binding(role: str, metadata: dict) -> dict:
    manifest = tomllib.loads(metadata["Cargo.toml"].decode())
    package = manifest["package"]
    require(package["name"] == role and package["version"] == BINDING, "binding version")
    require(package["license"] == "Apache-2.0 OR MIT", "binding license")
    features = manifest["features"]
    require("sandbox" in features, "sandbox feature missing")
    if role == "cef":
        require("sandbox" in features["default"]
                and "cef-dll-sys/sandbox" in features["sandbox"], "sandbox defaults")
    lock = tomllib.loads(metadata["Cargo.lock"].decode())["package"]
    require(any(p["name"] == "download-cef" and p["version"] == "3.0.1" for p in lock),
            "unexpected download-cef version")
    return {"lock_entries": len(lock), "license": package["license"]}


# An independent native QA comparison. Never pair this SDK with the default
# Rust bindings or the 158 signed catalog. There is no automatic fallback.
COMPARISON = "156.0.35+gee5e2fa+chromium-156.0.8078.149"
COMPARISON_ROOT = f"cef_binary_{COMPARISON}_windows64_minimal"
WINDOWS_SDK = {
    VERSION: PINS["minimal"],
    COMPARISON: Pin(
        COMPARISON_ROOT + ".tar.xz", 142917796,
        "4220c0606d745d0b1e2f0e268dedb98843137e22466efde4e190094d9ea89699",
        COMPARISON_ROOT + "/", "637c2ca5b4d0ba851a19dd906517ad4373f8eae6",
    ),
}
SANDBOX_HASH = {VERSION: "289b33a8be8a12a3", COMPARISON: "3b66cadf26145637"}


def notices(version: str) -> dict:
    require(version in WINDOWS_SDK, "unknown Windows CEF build")
    if version == VERSION:
        return NOTICES
    return {**NOTICES, "CREDITS.html": "13cbdb584882d6f8a356e46db986f86b660fe1a357e2ab05d4e6a37aec437e69"}


def check_distribution(role: str, inventory: dict, metadata: dict, *, version: str = VERSION) -> dict:
    require(role == "minimal" or (role == "signed" and version == VERSION), "unexpected distribution")
    for name, digest in notices(version).items():
        require(inventory.get(name, {}).get("sha256") == digest, "required notice mismatch")
    require(version in metadata["README.txt"].decode(), "distribution version")
    dll = "Release/"
    assets = "Resources/" if role == "minimal" else "Release/"
    for key in ("libcef.dll", "chrome_elf.dll", "v8_context_snapshot.bin"):
        require(dll + key in inventory, "missing CEF runtime file")
    for key in ("icudtl.dat", "resources.pak"):
        require(assets + key in inventory, "missing CEF resource")
    bootstraps = sorted(k for k in inventory if k.lower().endswith(".exe"))
    if role == "minimal":
        require({"Release/bootstrap.exe", "Release/bootstrapc.exe"} <= set(bootstraps),
                "missing bootstrap")
        require("include/cef_version.h" in inventory and "Release/libcef.lib" in inventory,
                "missing build inputs")
    else:
        signed = json.loads(metadata["cef_version.json"])
        require(signed["version_full"] == VERSION and signed["platform"] == "windows64"
                and signed["abi_hash"] == SANDBOX_HASH[VERSION], "signed distribution identity")
        require("catalog.cat" in inventory, "missing catalog")
    return {"executables": bootstraps, "libcef_sha256": inventory[dll + "libcef.dll"]["sha256"]}


def verify(directory: Path, full: bool = False) -> dict:
    result = {}
    for role, pin in PINS.items():
        inventory, metadata = inspect(directory, pin)
        info = (check_binding(role, metadata) if role.startswith("cef")
                else check_distribution(role, inventory, metadata))
        result[role] = {
            "archive": pin.filename, "sha256": pin.digest,
            "files": len(inventory), "expanded": sum(v["bytes"] for v in inventory.values()),
            **info,
        }
        if full:
            result[role]["inventory"] = inventory
    return {"scope": "windows64-offline-inputs-only", "artifacts": result}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--full", action="store_true", help="Include each file digest and size")
    args = parser.parse_args()
    print(json.dumps(verify(args.directory, args.full), indent=2, sort_keys=True))
