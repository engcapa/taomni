"""Pin the isolated Linux comparison separately from the vendor SDK.

This consumes an explicit, already built, local Linux CEF 158 checkout.
The original vendor archive, headers, SDK and all release pins stay intact.
The output receipt is for testing only and is never a release approval.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys

from runtime import current, canonical, digest, ordinary, require, posix_runtime as sdk

POLICY = Path(__file__).with_name("linux-sdk-policy.json")
RELEASE = {"libcef.so", "libvk_swiftshader.so", "libvulkan.so.1", "vk_swiftshader_icd.json",
           "v8_context_snapshot.bin"}
STATIC = {"chrome_100_percent.pak", "chrome_200_percent.pak", "icudtl.dat", "resources.pak"}


def local():
    require(sys.platform == "linux" and current() == "linux-x86_64"
            and os.getuid() != 0 and not os.getenv("GITHUB_ACTIONS"),
            "The external namespace comparison is local Linux x86-64 only")


def inventory(root):
    entries = set()
    for path in (root / "locales").glob("*.pak"):
        require(re.fullmatch("[a-zA-Z0-9_-]+[.]pak", path.name), "Unexpected locale")
        # Chromium pseudo-locales are build-time test fixtures. The CEF
        # minimal SDK does not distribute them.
        if not re.fullmatch("(ar-XB|en-XA)(_(FEMININE|MASCULINE|NEUTER))?[.]pak", path.name):
            entries.add("locales/" + path.name)
    files = sorted(entries | RELEASE | STATIC)
    names = sorted([*files, "CREDITS.html", "LICENSE.txt", sdk.APP])
    require(len(names) == 232 and hashlib.sha256("".join(n + "\n" for n in names).encode()).hexdigest()
            == sdk.LINUX_NAMES, "Wrong namespace build resource set")
    return files


def headers():
    return {Path(name).name: value for name, value in json.loads(POLICY.read_bytes())["policy"].items()
            if Path(name).name.startswith("taomni_") and name.endswith(".h")}


def pin(source, output, destination):
    local()
    policy = json.loads(POLICY.read_bytes())
    for name, value in policy["policy"].items():
        require(digest(source / name) == value, "Modified CEF or sandbox input " + name)
    require(digest(output / "args.gn") == policy["gn"]
            and sdk.CEF in (output / "gen/cef/include/cef_version.h").read_text(),
            "Wrong build recipe or Chromium version")
    names = inventory(output)
    destination.mkdir(mode=0o700, exist_ok=False)
    (destination / "headers").mkdir(mode=0o700)
    (destination / "locales").mkdir(mode=0o700)
    for name, value in headers().items():
        path = destination / "headers" / name
        shutil.copyfile(source / "sandbox/linux/services" / name, path)
        path.chmod(0o400)
        require(digest(path) == value, "Mismatched service headers")
    data = {"schema": 1, "sdk": sdk.CEF, "policy": digest(POLICY), "files": {}}
    for name in names:
        origin, path = output / name, destination / name
        require(origin.resolve(strict=True) == origin and origin.is_file(), "Unexpected output link")
        before = digest(origin)
        shutil.copyfile(origin, path)
        path.chmod(0o400)
        ordinary(path)
        require(digest(path) == before == digest(origin), "Output changed while assembling the pinned SDK")
        data["files"][name] = before
    manifest = destination / "kit.json"
    manifest.write_bytes(canonical(data))
    manifest.chmod(0o400)
    return digest(manifest)


class Kit:
    def __init__(self, path, sha, *, iris=False):
        local()
        require(path.is_absolute() and path.resolve(strict=True) == path and path.is_dir(),
                "Unrecognized Linux comparison kit")
        seal = path / "kit.json"
        ordinary(seal)
        require(seal.stat().st_size < 65536 and re.fullmatch("[0-9a-f]{64}", sha)
                and digest(seal) == sha, "Expected the exact, separately pinned assembly receipt")
        record = json.loads(seal.read_bytes())
        require(set(record) == {"schema", "sdk", "policy", "files"}
                and record["policy"] == digest(POLICY) and record["sdk"] == sdk.CEF and record["schema"] == 1
                and sorted(record["files"]) == inventory(path), "Unexpected assembly identity")
        self.path = path
        self.files = record["files"]
        self.identity = {"sha256": sha, "policy": record["policy"],
                         "graphics": "iris" if iris else "software-compositor"}
        self.iris = iris

    def assemble(self, stage):
        # Copy only approved files into the temporary build tree. Keep the
        # installed CEF client and its corresponding V8 snapshot together.
        include = stage.parent / "namespace"
        include.mkdir(mode=0o700)
        for name, value in headers().items():
            origin = self.path / "headers" / name
            ordinary(origin)
            shutil.copyfile(origin, include / name)
            require(digest(include / name) == value, "Changed service header")
        from namespace_retirement import verify
        verify(include)
        for name, value in self.files.items():
            origin = self.path / name
            ordinary(origin)
            path = stage / ("Release" if name in RELEASE else "Resources") / name
            ordinary(path)
            path.unlink()
            shutil.copyfile(origin, path)
            path.chmod(0o400)
            require(digest(path) == value, "Changed compiled dependency")
        return [f"-DTAO_LINUX_NAMESPACE_SDK={include}", "-DTAO_LINUX_IRIS=" + ("ON" if self.iris else "OFF")]

    def confirm(self, raw):
        tree = json.loads(raw)["files"]
        require(all(tree[name]["sha256"] == sha for name, sha in self.files.items()),
                "The signed inventory differs from the pinned assembly")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("source", "output", "destination"):
        parser.add_argument(key, type=Path)
    options = parser.parse_args()
    print(pin(options.source.resolve(strict=True), options.output.resolve(strict=True),
              options.destination.resolve()))
