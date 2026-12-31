"""Read-only AC-00 Linux release inventory. Never runs the old application or installer."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[4]
PINS = json.loads(Path(__file__).with_suffix(".json").read_bytes())
HOST = "https://github.com/engcapa/taomni/releases/download/"
MEMBER = "usr/bin/taomni"
BLOCKED = ("tao-browser", "libcef", "cef.pak", "chrome-sandbox", ".taomni-plugin")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def stage(directory: Path, private: Path, name: str, pin: dict) -> None:
    """Give both existing signature verifiers only pinned, ordinary private inputs."""
    path = directory / name
    require(name == Path(name).name and path == path.resolve(), "redirected release path")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
        info = os.fstat(src.fileno())
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size == pin["size"],
                "wrong release asset type or size")
        with (private / name).open("xb+") as copy:
            shutil.copyfileobj(src, copy)
            copy.seek(0)
            require(hashlib.file_digest(copy, "sha256").hexdigest() == pin["sha256"],
                    "release asset digest mismatch")


def check_catalog(catalog: dict):
    require(catalog["sequence"] == 542 and len(catalog["plugins"]) == 19
            and len(catalog["legacyUpgrade"]) == 10, "unexpected release catalog")
    require("tao-browser" not in json.dumps(catalog).casefold(), "candidate collision in catalog")


def updater(tag: str, latest: dict, directory: Path) -> dict:
    version = tag.removeprefix("v")
    image = f"Taomni_{version}_amd64.AppImage"
    keys = {
        "linux-x86_64": image,
        "linux-x86_64-appimage": image,
        "linux-x86_64-deb": f"Taomni_{version}_amd64.deb",
        "linux-x86_64-rpm": f"Taomni-{version}-1.x86_64.rpm",
    }
    linux = {k: v for k, v in latest["platforms"].items() if k.startswith("linux-")}
    require(latest["version"].removeprefix("v") == version and linux.keys() == keys.keys(),
            "wrong release or Linux targets")
    for key, name in keys.items():
        require(linux[key]["url"] == HOST + tag + "/" + name
                and linux[key]["signature"].strip() == (directory / (name + ".sig")).read_text().strip(),
                "Linux updater binding changed")
    return {name.rsplit(".", 1)[1]: directory / name for name in keys.values()}


def inspect_payload(entries: list[str], payload: bytes, pin: dict) -> dict:
    paths = [s.removeprefix("./").removeprefix("squashfs-root/") for s in entries]
    require(len(paths) == pin["entries"] and paths.count(MEMBER) == 1, "unexpected package layout")
    require(not any(match in name.casefold() for name in paths for match in BLOCKED),
            "candidate collision in package")
    require(payload[:6] == b"\x7fELF\x02\x01" and payload[18:20] == b"\x3e\x00"
            and hashlib.sha256(payload).hexdigest() == pin["sha256"], "wrong desktop binary")
    return {**pin, "elfBytes": len(payload)}


def package(kind: str, path: Path, pin: dict) -> dict:
    if kind == "AppImage":
        sys.path.insert(0, str(ROOT / "scripts"))
        try:
            from linux_appimage import squashfs_offset
        finally:
            sys.path.pop(0)
        prefix = ["unsquashfs", "-processors", "1", "-no-progress", "-o", str(squashfs_offset(path))]
        data = subprocess.check_output([*prefix, "-ls", path])
        payload = subprocess.check_output([*prefix, "-cat", path, MEMBER])
    elif kind == "rpm":
        data = subprocess.check_output(["bsdtar", "-tf", path])
        payload = subprocess.check_output(["bsdtar", "-xOf", path, "./" + MEMBER])
    else:
        require(kind == "deb", "unexpected asset format")
        tar = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", path])
        data = subprocess.check_output(["bsdtar", "-tf", "-"], input=tar)
        payload = subprocess.check_output(["bsdtar", "-xOf", "-", MEMBER], input=tar)
    return inspect_payload(data.decode("utf-8").splitlines(), payload, pin)


def inventory(directory: Path, tag: str) -> dict:
    pin = PINS[tag]
    with TemporaryDirectory(prefix="bv2-inventory-") as tmp:
        private = Path(tmp)
        for name, info in pin["assets"].items():
            stage(directory / tag, private, name, info)
        for command in (
            ["node", "scripts/verify-updater-signatures.mjs", private],
            ["cargo", "run", "--locked", "--offline", "--quiet", "--manifest-path",
             "scripts/plugin-package/Cargo.toml", "--", "--verify-catalog-signature", private],
        ):
            subprocess.run(command, cwd=ROOT, check=True, stdout=sys.stderr)
        check_catalog(json.loads((private / "modules.json").read_bytes()))
        packages = updater(tag, json.loads((private / "latest.json").read_bytes()), private)
        return {kind: package(kind, path, pin["payloads"][kind]) for kind, path in packages.items()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("assets", type=Path, help="parent of v0.6.13/ and v0.6.14/")
    options = parser.parse_args()
    print(json.dumps({tag: inventory(options.assets.absolute(), tag) for tag in PINS}, indent=2))
