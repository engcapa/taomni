"""Build platform-native CEF bundles and verify every SDK file before signing."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import quote

NATIVE = Path("src-tauri/plugins/tao-browser/native").resolve()
VERSION = "158.0.7+g8900448+chromium-158.0.8127.108"
SDKS = {
    "windows-aarch64": ("windowsarm64", 174242410, "ef8965a84d83c93cd8199dfab6e74f53e461695b4f5ec255dc02c99846988bbf"),
    "linux-aarch64": ("linuxarm64", 435642106, "db98ffce22dc76d5cadc4a5ca3df0b861a17515d597d05112c7966511352e405"),
    "linux-x86_64": ("linux64", 339832832, "c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085"),
    "darwin-aarch64": ("macosarm64", 140860980, "45a375d112040bd5b1aa38df1dedb6152b5bc44fd5cf5ee5fca85a3050aa7647"),
    "darwin-x86_64": ("macosx64", 149281486, "6f1e4bd48023e639dbdca3fa16beaffcefe2903fdace7cb45a1e5a0a7295acd8"),
}
FRAMEWORK = "tao_browser.app/Contents/Frameworks/"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch(platform, root):
    name, size, pin = SDKS[platform]
    folder = f"cef_binary_{VERSION}_{name}_minimal"
    url = "https://cef-builds.spotifycdn.com/" + quote(folder + ".tar.bz2")
    package = root / "cef.tar.bz2"
    subprocess.run(["curl", "--fail", "--silent", "--show-error", "--retry", "3",
                    "--proto", "=https", "--max-filesize", str(size), "--max-time", "600",
                    "--output", package, url], check=True)
    require(package.stat().st_size == size and digest(package) == pin, "wrong SDK digest")
    with tarfile.open(package, mode="r|bz2") as archive:
        for member in archive:
            require((member.isfile() or member.isdir()) and not member.issparse()
                    and member.name.split("/")[0] == folder, "unexpected SDK member")
            archive.extract(member, root, filter="data")
    return root / folder


def vendor(platform, sdk):
    for path in sdk.rglob("*"):
        if not path.is_file():
            continue
        name = path.relative_to(sdk).as_posix()
        if name in ("LICENSE.txt", "CREDITS.html"):
            yield name, path
        elif platform.startswith("darwin"):
            if name.startswith("Release/Chromium Embedded Framework.framework/"):
                yield FRAMEWORK + name[8:], path
        elif name.startswith("Resources/"):
            yield name[10:], path
        elif name.startswith("Release/") and path.name not in (
                "libcef.lib", "bootstrapc.exe", "chrome-sandbox"):
            yield "taomni_browser.exe" if path.name == "bootstrap.exe" else name[8:], path


def inventory(runtime):
    files = {}
    for path in runtime.rglob("*"):
        require(not path.is_symlink(), "indirect browser resource")
        if path.is_file():
            files[path.relative_to(runtime).as_posix()] = {
                "bytes": path.stat().st_size, "sha256": digest(path)}
    return json.dumps({"cef": "158.0.7", "files": files}, separators=(",", ":"), sort_keys=True).encode()


def compile_client(platform, sdk, build, runtime):
    windows = platform.startswith("windows")
    mac = platform.startswith("darwin")
    arch = "arm64" if platform.endswith("aarch64") else "x86_64"
    source = NATIVE if windows else NATIVE / "posix"
    args = ["cmake", "-G", "Ninja", "-S", source, "-B", build, f"-DCEF_ROOT={sdk}",
            "-DCMAKE_BUILD_TYPE=Release", "-DUSE_SANDBOX=ON", f"-DPROJECT_ARCH={arch}"]
    if windows:
        args.extend(["-DUSE_INSTALLER=OFF", "-DUSE_ATL=OFF", "-DTAO_WINDOWS_CANDIDATE=ON",
                     "-DCMAKE_CXX_COMPILER=cl.exe", "-DCMAKE_C_COMPILER=cl.exe"])
    if mac:
        args.append(f"-DCMAKE_OSX_ARCHITECTURES={arch}")
    if platform.startswith("linux"):
        args.extend(["-DCMAKE_CXX_COMPILER=g++-12", "-DCMAKE_C_COMPILER=gcc-12"])
    subprocess.run(args, check=True)
    subprocess.run(["cmake", "--build", build, "--parallel", "4", "--target",
                    "taomni_browser" if windows else "tao_browser"], check=True)
    runtime.mkdir()
    if mac:
        shutil.copytree(build / "Release/tao_browser.app", runtime / "tao_browser.app")
    elif windows:
        shutil.copyfile(build / "taomni_browser.dll", runtime / "taomni_browser.dll")
    else:
        shutil.copyfile(build / "Release/tao_browser", runtime / "tao_browser")
    for name, path in vendor(platform, sdk):
        dest = runtime / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        if not dest.exists():
            shutil.copyfile(path, dest)
    data = inventory(runtime)
    Path("cef-index.json").write_bytes(data)
    if windows:
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf8") as out:
            print("TAOMNI_CEF_ARM_INDEX=" + hashlib.sha256(data).hexdigest(), file=out)


def check_arch(path, platform):
    with path.open("rb") as stream:
        header = stream.read(4096)
    arm = platform.endswith("aarch64")
    if platform.startswith("windows"):
        offset = int.from_bytes(header[60:64], "little")
        valid = (header[:2] == b"MZ" and header[offset:offset+6] ==
                 b"PE\0\0" + (b"\x64\xaa" if arm else b"\x64\x86"))
    elif platform.startswith("darwin"):
        valid = header[:8] == b"\xcf\xfa\xed\xfe" + bytes([12 if arm else 7, 0, 0, 1])
    else:
        valid = header[:6] == b"\x7fELF\x02\x01" and header[18:20] == bytes([183 if arm else 62, 0])
    require(valid, f"incorrect {platform} image: {path}")


def verify(platform, sdk, payload):
    runtime = payload / "runtime"
    data = inventory(runtime)
    require(data == (payload / "cef-index.json").read_bytes(), "runtime inventory mismatch")
    remaining = set(json.loads(data)["files"])
    for name, source in vendor(platform, sdk):
        require(digest(source) == digest(runtime / name), f"unexpected SDK bytes: {name}")
        remaining.remove(name)
    manifest = json.loads((payload / "module.json").read_bytes())
    host = payload / manifest["entry"]["host"]
    check_arch(host, platform)
    if platform.startswith("darwin"):
        apps = ["tao_browser.app"] + [FRAMEWORK + "tao_browser Helper" + suffix + ".app"
            for suffix in ("", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)")]
        for app in apps:
            exe = app + "/Contents/MacOS/" + Path(app).stem
            check_arch(runtime / exe, platform)
            for key in (exe, app + "/Contents/Info.plist"):
                remaining.remove(key)
            remaining.discard(app + "/Contents/PkgInfo")
            remaining.discard(app + "/Contents/_CodeSignature/CodeResources")
    elif platform.startswith("linux"):
        check_arch(runtime / "tao_browser", platform)
        remaining.remove("tao_browser")
    else:
        check_arch(runtime / "taomni_browser.dll", platform)
        remaining.remove("taomni_browser.dll")
        require(hashlib.sha256(data).hexdigest().encode() in host.read_bytes(), "unbound ARM host")
    require(not remaining, f"unexpected CEF resources: {remaining}")
    print(f"Verified {platform} SDK, client and runtime inventory")


if __name__ == "__main__":
    mode, platform, directory = sys.argv[1:]
    path = Path(directory)
    if mode == "index":
        (path / "cef-index.json").write_bytes(inventory(path / "runtime"))
    elif mode == "attach":
        Path("browser-runtime").rename(path / "runtime")
        Path("cef-index.json").rename(path / "cef-index.json")
    else:
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder).resolve()
            sdk = fetch(platform, base)
            if mode == "build":
                compile_client(platform, sdk, base / "build", path)
            elif mode == "verify":
                verify(platform, sdk, path)
            else:
                raise ValueError(mode)
