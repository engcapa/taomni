"""Build the public Windows CEF runtime without a QA host or any signing credentials."""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.parse

ROOT = Path(__file__).resolve().parents[3]
PLUGIN = ROOT / "src-tauri/plugins/tao-browser"
sys.path.insert(0, str(ROOT / "scripts/browser-v2"))
sys.path.insert(0, str(PLUGIN / "packaging"))
from verify_cef_windows import NOTICES, PINS, check_distribution, inspect, relative, require
from windows import digest, public_index

SDK = PINS["minimal"]


def download(folder: Path) -> None:
    url = "https://cef-builds.spotifycdn.com/" + urllib.parse.quote(SDK.filename)
    subprocess.run([
        "curl.exe", "--fail", "--silent", "--show-error", "--proto", "=https",
        "--max-filesize", str(SDK.size), "--retry", "3", "--max-time", "600",
        "--output", str(folder / SDK.filename), url,
    ], check=True)


def destination(name: str, runtime: Path, sdk: Path) -> Path | None:
    if name in NOTICES:
        return runtime / name
    if name.startswith(("cmake/", "include/", "libcef_dll/")) or name in {
        "Release/libcef.lib", "README.txt", "CMakeLists.txt",
    }:
        return sdk / name
    if name.startswith("Resources/"):
        return runtime / name.removeprefix("Resources/")
    if name.startswith("Release/") and name != "Release/bootstrapc.exe":
        return runtime / ("taomni_browser.exe" if name == "Release/bootstrap.exe"
                          else name.removeprefix("Release/"))
    return None


def extract(cache: Path, sdk: Path, runtime: Path) -> None:
    files, metadata = inspect(cache, SDK)
    check_distribution("minimal", files, metadata)
    runtime.mkdir()
    sdk.mkdir()
    with (cache / SDK.filename).open("rb") as source:
        require(hashlib.file_digest(source, "sha256").hexdigest() == SDK.digest, "changed SDK")
        source.seek(0)
        with tarfile.open(fileobj=source, mode="r|*") as archive:
            for member in archive:
                if member.isdir():
                    continue
                name = relative(member.name, SDK.root)
                require(member.isfile() and not member.issparse() and name in files
                        and member.size == files[name]["bytes"], "unexpected SDK file")
                target = destination(name, runtime, sdk)
                if target is None:
                    continue
                target.parent.mkdir(parents=True, exist_ok=True)
                require(target.resolve() == target, "indirect output")
                with archive.extractfile(member) as src, target.open("xb") as dest:
                    shutil.copyfileobj(src, dest)
                require(digest(target) == files[name]["sha256"], "damaged SDK file")
    shutil.copyfile(runtime / "LICENSE.txt", sdk / "LICENSE.txt")


def compile_client(native: Path, sdk: Path, runtime: Path, objects: Path) -> None:
    subprocess.run([
        "cmake", "-G", "Ninja", "-S", str(native), "-B", str(objects),
        f"-DCEF_ROOT={sdk}", "-DCMAKE_BUILD_TYPE=Release", "-DUSE_SANDBOX=ON",
        "-DUSE_INSTALLER=OFF", "-DUSE_ATL=OFF", "-DCMAKE_CXX_COMPILER=cl.exe",
        "-DCMAKE_C_COMPILER=cl.exe", "-DTAO_WINDOWS_CANDIDATE=ON",
    ], check=True)
    # The wrapper logs __FILE__. Keep disposable SDK roots and runner
    # checkout paths out of the PE and of the reviewed inventory.
    env = os.environ.copy()
    env["_CL_"] = (
        rf'/experimental:deterministic "/pathmap:{sdk}=X:\cef" '
        rf'"/pathmap:{native}=X:\tao-browser" '
        rf'"/pathmap:{objects}=X:\build"'
    )
    subprocess.run(["cmake", "--build", str(objects), "--parallel", "8"],
                   env=env, check=True)
    client = runtime / "taomni_browser.dll"
    shutil.copyfile(objects / client.name, client)
    print(f"Windows CEF client SHA-256 {digest(client)}", flush=True)


def build(cache: Path | None, output: Path) -> None:
    require(not output.exists() and not output.is_symlink(), "output must be fresh")
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        root = Path(temp).resolve(strict=True)
        if cache is None:
            download(root)
        sdk, runtime, objects = root / "sdk", root / "runtime", root / "objects"
        extract(cache or root, sdk, runtime)
        compile_client(PLUGIN / "native", sdk, runtime, objects)
        index = public_index(runtime)
        print(f"Windows CEF inventory SHA-256 {hashlib.sha256(index).hexdigest()}", flush=True)
        runtime.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, help="Use the local, pinned minimal archive offline")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    build(args.cache, args.output.absolute())
