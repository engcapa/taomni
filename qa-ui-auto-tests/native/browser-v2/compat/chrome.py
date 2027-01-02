"""Prepare the independently versioned Chrome for Testing desktop comparison."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import stat
import subprocess

# Google Chrome for Testing known-good 158.0.8127 branch, immediately
# adjacent to the CEF 158.0.8127.108 patch. No milestone auto-updates.
VERSION = "158.0.8127.107"
ARCHIVES = {
    "linux64": (208053173, "6cd5523dce2a8fe69e1578f36602afcee2ddda3d89ca8030abe25d60929353f7"),
    "mac-arm64": (200359156, "e4d6b2ed13ff288fc7500bb6e7398a20c173e74457f8514c0fb930811952f300"),
    "mac-x64": (213038890, "49db2fdd120d18f9ca856ddffd1c99e4308ae839e52898c44e1652b0b65a686e"),
    "win64": (215816316, "d0a7815ae8a34213d3ebf1a212f012b19465d85d2d1518158e3fe27126214337"),
}


def require(value, error):
    if not value:
        raise RuntimeError(error)


def fingerprint(file):
    info = file.lstat()
    require(file.resolve(strict=True) == file and stat.S_ISREG(info.st_mode) and info.st_nlink == 1,
            "Expected a single ordinary file")
    with file.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def provision(cache: Path, target: Path):
    kind = {("Linux", "x86_64"): "linux64", ("Windows", "amd64"): "win64",
            ("Darwin", "arm64"): "mac-arm64", ("Darwin", "x86_64"): "mac-x64"}[
                platform.system(), platform.machine().lower()]
    size, sha = ARCHIVES[kind]
    archive = cache / f"chrome-{kind}.zip"
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    if not archive.exists():
        url = f"https://storage.googleapis.com/chrome-for-testing-public/{VERSION}/{kind}/{archive.name}"
        temp = archive.with_suffix(".zip.part")
        require(not os.path.lexists(temp), "Previous Chrome download incomplete")
        subprocess.run(["curl.exe" if os.name == "nt" else "curl", "-q", "--fail", "-Ss", "--proto", "=https",
                        "--retry", "3", "--max-time", "900", "--max-filesize", str(size),
                        "--output", temp, url], check=True)
        require(temp.stat().st_size == size and fingerprint(temp) == sha, "Chrome download mismatch")
        temp.rename(archive)
    require(archive.stat().st_size == size and fingerprint(archive) == sha, "Unexpected Chrome package")
    hosted_win = kind == "win64" and os.getenv("GITHUB_ACTIONS") == "true"
    if not hosted_win:
        target.mkdir(mode=0o700, parents=True, exist_ok=False)
    if kind.startswith("mac-"):
        subprocess.run(["ditto", "-x", "-k", archive, target], check=True)
        leaf = "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
    elif kind == "win64":
        if hosted_win:
            from windows_chrome_install import install
            install(archive, target, ARCHIVES["win64"])
        else:
            subprocess.run(["tar.exe", "-xf", archive, "-C", target], check=True)
        leaf = "chrome.exe"
    else:
        subprocess.run(["unzip", "-q", archive, "-d", target], check=True)
        leaf = "chrome"
    browser = target / f"chrome-{kind}" / leaf
    receipt = dict(version=VERSION, platform=kind, archive=sha, executable=fingerprint(browser))
    (target / "reference.json").write_text(json.dumps(receipt, indent=2), encoding="utf-8")
    print(browser)
    return browser


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--cache", required=True, type=Path)
    parser.add_argument("--target", required=True, type=Path)
    opts = parser.parse_args()
    provision(opts.cache.resolve(), opts.target.resolve())
