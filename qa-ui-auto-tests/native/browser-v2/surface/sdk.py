"""Offline SDK admission for local Linux/macOS compile checks.

The archive must already be present. No downloader, platform trust or CEF
execution. These SDK checks do not attest to a signed runtime installation.
"""
from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import tarfile

VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
PINS = {
    "linux64": (339832832, "c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085"),
    "macosarm64": (140860980, "45a375d112040bd5b1aa38df1dedb6152b5bc44fd5cf5ee5fca85a3050aa7647"),
    "macosx64": (149281486, "6f1e4bd48023e639dbdca3fa16beaffcefe2903fdace7cb45a1e5a0a7295acd8"),
}


def extract(cache: Path, platform: str, target: Path, *, headers: bool):
    name = f"cef_binary_{VERSION}_{platform}_minimal"
    archive = cache / (name + ".tar.bz2")
    size, sha = PINS[platform]
    if archive.is_symlink() or not archive.is_file() or archive.stat().st_size != size:
        raise ValueError("missing pinned archive")
    with archive.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != sha:
            raise ValueError("wrong SDK digest")
        source.seek(0)
        target.mkdir(mode=0o700, exist_ok=False)
        with tarfile.open(fileobj=source, mode="r|bz2") as sdk:
            for entry in sdk:
                if entry.name == name and entry.isdir():
                    continue
                if not entry.name.startswith(name + "/") or "\\" in entry.name:
                    raise ValueError("unexpected SDK path")
                relative = entry.name[len(name) + 1:]
                if headers and relative.split("/", 1)[0] not in {"include", "cmake", "LICENSE.txt", "README.txt"}:
                    continue
                if ".." in relative.split("/") or not (entry.isfile() or entry.isdir() or entry.issym()):
                    raise ValueError("unexpected SDK member")
                sdk.extract(entry, target, filter="data")
    root = target / name
    if not (root / "include/cef_version.h").is_file() or not (root / "cmake/FindCEF.cmake").is_file():
        raise ValueError("missing CEF SDK inputs")
    return root


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("platform", choices=sorted(PINS))
    parser.add_argument("destination", type=Path)
    parser.add_argument("--headers", action="store_true")
    args = parser.parse_args()
    print(extract(args.cache, args.platform, args.destination, headers=args.headers))
