"""Offline Linux x86-64 CEF SDK admission for the isolated QA prototype."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import stat
import tarfile
import tempfile


VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
COMMIT = "89004482e7003e635a6178275ac8c294c1512103"
CHROMIUM = "5ff9b21a37fbc784561076fb23670ae4694bb605"
API_HASH = "8897ebe542a667ae7611766e9f5be0d6d3d4d471"
API = 15800
INDEX_SHA256 = "552592c6f32bb3664b0b5efdb38e8b99052cb7fc7c19e30db6f637ae4f68dfc4"
LIBRARY_SHA256 = "bb53fd6cb222177012dd6ef41186ccb6abe6f19d2beabea22a2c8606bec353a3"
LICENSE_SHA256 = "058c3827ffb827ff3edda471ae7e1bb1d1aa5931985f0126043ccd33409e792f"
CREDITS_SHA256 = "dfb7dd8d2377ba0c1eb35690fa60019a6c4b2cf2d732a6ffe64191b3b427d3d0"
LIBRARIES = ("libcef.so", "libvk_swiftshader.so", "libvulkan.so.1")
RELEASE = (*LIBRARIES, "v8_context_snapshot.bin", "vk_swiftshader_icd.json")
NOTICES = ("CREDITS.html", "LICENSE.txt", "README.txt")


@dataclass(frozen=True)
class Pin:
    name: str
    size: int
    sha256: str
    upstream_sha1: str


PIN = Pin(
    f"cef_binary_{VERSION}_linux64_minimal", 339832832,
    "c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085",
    "8254a68ce46a6eff19c76ad964dcab5f5d50b02d",
)


def require(condition, message: str):
    if not condition:
        raise ValueError(message)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def canonical(value) -> bytes:
    return json.dumps(value, allow_nan=False, sort_keys=True, separators=(",", ":")).encode("ascii")


def index_hash(value) -> str:
    return hashlib.sha256(canonical(value)).hexdigest()


def relative(name: str) -> str:
    require(name.isascii() and name.isprintable() and "\\" not in name and len(name) <= 512,
            "invalid member name")
    for part in name.split("/"):
        require(part not in ("", ".", "..") and part.strip() == part and len(part) <= 255,
                "invalid member component")
    return name


def regular(path: Path):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and path.resolve() == path,
            "expected an unredirected single-link file")
    return info


def unpack(archive: Path, stage: Path, pin: Pin = PIN) -> dict:
    """Consume only a pre-hashed local file. Never restore links, modes or ownership."""
    info = regular(archive)
    require(info.st_size == pin.size, "archive size mismatch")
    require(stat.S_ISDIR(stage.lstat().st_mode), "not a directory")
    require(stage.resolve() == stage and not any(stage.iterdir()), "need an empty staging tree")
    seen = set()
    files = {}
    total = 0
    with archive.open("rb") as stream:
        require(os.path.samestat(os.fstat(stream.fileno()), info), "archive replaced")
        for algo, expected in (("sha256", pin.sha256), ("sha1", pin.upstream_sha1)):
            require(hashlib.file_digest(stream, algo).hexdigest() == expected, f"{algo} mismatch")
            stream.seek(0)
        with tarfile.open(fileobj=stream, mode="r|bz2", bufsize=256 * 1024) as package:
            for item in package:
                path = relative(item.name)
                require(path.casefold() not in seen and len(seen) < 10000, "duplicate or excess members")
                seen.add(path.casefold())
                if path == pin.name and item.isdir():
                    continue
                require(path.startswith(pin.name + "/"), "unexpected SDK root")
                if item.isdir():
                    continue
                require(item.isreg() and not item.issparse(), "unexpected SDK member type")
                total += item.size
                require(0 <= item.size and total <= 2 * 1024**3, "SDK expansion limit")
                name = path[len(pin.name) + 1:]
                dest = stage / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                require(dest.resolve() == dest, "redirected destination")
                sha = hashlib.sha256()
                with package.extractfile(item) as src, dest.open("xb") as out:
                    while chunk := src.read(1024 * 1024):
                        sha.update(chunk)
                        out.write(chunk)
                    require(out.tell() == item.size, "truncated SDK member")
                files[name] = {"bytes": item.size, "sha256": sha.hexdigest()}
        stream.seek(0)
        require(hashlib.file_digest(stream, "sha256").hexdigest() == pin.sha256, "archive changed")
    return files


def check_index(files: dict) -> None:
    require(index_hash(files) == INDEX_SHA256, "SDK inventory mismatch")
    for path, expected in (
        ("Release/libcef.so", LIBRARY_SHA256),
        ("LICENSE.txt", LICENSE_SHA256),
        ("CREDITS.html", CREDITS_SHA256),
    ):
        require(files[path]["sha256"] == expected, f"incorrect {path}")
    # Inspect the official mode-stripped helper, but never install it.
    require({name[8:] for name in files if name.startswith("Release/")}
            == {*RELEASE, "chrome-sandbox"}, "unreviewed Release file")


def pinned_sdk(cache: Path) -> dict:
    """Recheck every build input against the reviewed index, including headers."""
    root = cache / "sdk"
    index = cache / "sdk-files.json"
    require(regular(index).st_size <= 1024**2, "oversize inventory")
    files = json.loads(index.read_bytes())
    check_index(files)
    verify_tree(root, files)
    readme = (root / "README.txt").read_text(encoding="utf-8")
    header = (root / "include/cef_version.h").read_text(encoding="utf-8")
    hashes = (root / "include/cef_api_versions.h").read_text(encoding="utf-8")
    require(all(token in readme for token in (VERSION, "@" + COMMIT, "@" + CHROMIUM, "Linux")),
            "SDK origin mismatch")
    require(f'#define CEF_VERSION "{VERSION}"' in header and f'#define CEF_COMMIT_HASH "{COMMIT}"' in header
            and '#define CEF_SANDBOX_COMPAT_HASH ""' in header, "CEF version mismatch")
    require(f'#elif defined(OS_LINUX)\n#define CEF_API_HASH_{API} "{API_HASH}"' in hashes,
            "Linux CEF API mismatch")
    return files


def verify_tree(root: Path, files: dict) -> None:
    expected_dirs = {parent.as_posix() for key in files for parent in Path(relative(key)).parents}
    seen = set()
    stack = [root]
    while stack:
        folder = stack.pop()
        require(stat.S_ISDIR(folder.lstat().st_mode) and folder.resolve() == folder
                and folder.relative_to(root).as_posix() in expected_dirs, "unexpected directory")
        for path in folder.iterdir():
            if stat.S_ISDIR(path.lstat().st_mode):
                stack.append(path)
                continue
            name = path.relative_to(root).as_posix()
            require(name in files and name not in seen, "unexpected file")
            info = regular(path)
            require(not info.st_mode & (stat.S_ISUID | stat.S_ISGID) and
                    "security.capability" not in os.listxattr(path), "privileged file")
            require(info.st_size == files[name]["bytes"] and digest(path) == files[name]["sha256"],
                    f"file mismatch: {name}")
            seen.add(name)
    require(seen == set(files), "incomplete tree")


def layout(files: dict) -> dict[str, str]:
    """Preserve all locale variants. Exclude build inputs and privileged helpers."""
    check_index(files)
    sources = {name: name for name in NOTICES}
    sources.update({name: "Release/" + name for name in RELEASE})
    for path in files:
        if path.startswith("Resources/"):
            name = relative(path.removeprefix("Resources/"))
            require(name not in sources and name != "chrome-sandbox", "layout collision")
            sources[name] = path
    require(len(sources) == 232 and "locales/en-US.pak" in sources, "incomplete runtime")
    return sources


def prepare(cache: Path) -> None:
    cache = cache.absolute()
    output = cache / "sdk"
    require(cache.resolve() == cache and not os.path.lexists(output), "unexpected cache location")
    with tempfile.TemporaryDirectory(dir=cache, prefix=".unpack-") as temp:
        stage = Path(temp)
        files = unpack(cache / (PIN.name + ".tar.bz2"), stage)
        check_index(files)
        print(len(files), sum(item["bytes"] for item in files.values()))
        with (cache / "sdk-files.json").open("x") as stream:
            json.dump(files, stream, sort_keys=True, indent=2)
        stage.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    prepare(parser.parse_args().cache)
