"""Build platform-native CEF bundles and verify every SDK file before signing."""
from __future__ import annotations

from contextlib import nullcontext
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import quote

# The signer checks out trusted tooling separately from the candidate.
# Never import helpers from the staged payload or a working directory.
PLUGIN = Path(__file__).resolve().parents[3] / "src-tauri/plugins/tao-browser"
NATIVE = PLUGIN / "native"
sys.path.insert(0, str(PLUGIN / "packaging"))
import posix_runtime as posix
from posix_runtime import digest, require

VERSION = posix.CEF
SDKS = {
    "windows-aarch64": ("windowsarm64", 174242410, "ef8965a84d83c93cd8199dfab6e74f53e461695b4f5ec255dc02c99846988bbf"),
    "linux-aarch64": ("linuxarm64", 435642106, "db98ffce22dc76d5cadc4a5ca3df0b861a17515d597d05112c7966511352e405"),
    "linux-x86_64": ("linux64", 339832832, "c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085"),
    "darwin-aarch64": ("macosarm64", 140860980, "45a375d112040bd5b1aa38df1dedb6152b5bc44fd5cf5ee5fca85a3050aa7647"),
    "darwin-x86_64": ("macosx64", 149281486, "6f1e4bd48023e639dbdca3fa16beaffcefe2903fdace7cb45a1e5a0a7295acd8"),
}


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
            prefix = f"Release/{posix.FRAMEWORK}.framework/"
            if name.startswith(prefix):
                yield posix.CEF_VERSION + name.removeprefix(prefix), path
        elif name.startswith("Resources/"):
            yield name[10:], path
        elif name.startswith("Release/") and path.name not in (
                "libcef.lib", "bootstrapc.exe", "chrome-sandbox"):
            yield "taomni_browser.exe" if path.name == "bootstrap.exe" else name[8:], path


def inventory(runtime, platform="windows-x86_64"):
    require(platform in SDKS or platform == "windows-x86_64", "unknown inventory target")
    runtime = runtime.absolute()
    require(runtime.is_dir() and runtime.resolve(strict=True) == runtime, "indirect runtime root")
    files = {}
    for path in runtime.rglob("*"):
        require(not path.is_symlink(), "indirect browser resource")
        if path.is_dir():
            continue
        name = path.relative_to(runtime).as_posix()
        posix.add(files, name, path, posix.executable(name))
    if platform.startswith("linux-"):
        keys = "".join(n + "\n" for n in sorted(files))
        require(len(files) == 232 and hashlib.sha256(keys.encode()).hexdigest() == posix.LINUX_NAMES,
                "unrecognized Linux SDK inventory")
    if not platform.startswith("windows-"):
        return posix.encode(files, platform)
    files = {name: {"bytes": path.stat().st_size, "sha256": digest(path)}
             for name, (path, _) in files.items()}
    return json.dumps({"cef": "158.0.7", "files": files}, separators=(",", ":"), sort_keys=True).encode()


def compile_client(platform, sdk, build, runtime):
    windows = platform.startswith("windows")
    mac = platform.startswith("darwin")
    arch = "arm64" if platform.endswith("aarch64") else "x86_64"
    args = ["cmake", "-G", "Ninja", "-S", NATIVE, "-B", build, f"-DCEF_ROOT={sdk}",
            "-DCMAKE_BUILD_TYPE=Release", "-DUSE_SANDBOX=ON", f"-DPROJECT_ARCH={arch}"]
    if windows:
        args.extend(["-DUSE_INSTALLER=OFF", "-DUSE_ATL=OFF", "-DTAO_WINDOWS_CANDIDATE=ON",
                     "-DCMAKE_CXX_COMPILER=cl.exe", "-DCMAKE_C_COMPILER=cl.exe"])
    else:
        args.extend(["-DTAO_POSIX_CANDIDATE=ON", "-DTAO_POSIX_RELEASE=ON"])
    if mac:
        args.append(f"-DCMAKE_OSX_ARCHITECTURES={arch}")
    if platform.startswith("linux"):
        args.extend(["-DCMAKE_CXX_COMPILER=g++-12", "-DCMAKE_C_COMPILER=gcc-12"])
    subprocess.run(args, check=True)
    subprocess.run(["cmake", "--build", build, "--parallel", "4", "--target",
                    posix.APP], check=True)
    runtime.mkdir()
    if mac:
        for prefix in ("", posix.DIAGNOSTIC):
            shutil.copytree(build / "Release" / prefix / posix.APP_DIR,
                            runtime / prefix / posix.APP_DIR, symlinks=True)
        posix.flatten(runtime)
    elif windows:
        shutil.copyfile(build / "taomni_browser.dll", runtime / "taomni_browser.dll")
    else:
        shutil.copyfile(build / "Release" / posix.APP, runtime / posix.APP)
    for name, path in vendor(platform, sdk):
        dest = runtime / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        if not dest.exists():
            shutil.copyfile(path, dest)
    data = inventory(runtime, platform)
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
    data = inventory(runtime, platform)
    require(data == (payload / "cef-index.json").read_bytes(), "runtime inventory mismatch")
    remaining = set(json.loads(data)["files"])
    for name, source in vendor(platform, sdk):
        require(digest(source) == digest(runtime / name), f"unexpected SDK bytes: {name}")
        remaining.remove(name)
    manifest = json.loads((payload / "module.json").read_bytes())
    host_name = "taomni-plugin-tao-browser" + (".exe" if platform.startswith("windows-") else "")
    require(manifest["entry"]["host"] == host_name, "unexpected browser host path")
    host = payload / host_name
    posix.ordinary(host)
    check_arch(host, platform)
    if platform.startswith("darwin"):
        check_arch(runtime / posix.CEF_VERSION / posix.FRAMEWORK, platform)
        for diagnostic in (False, True):
            for bundle, name, identifier in posix.mac_bundles(posix.RELEASE_IDENTIFIER, diagnostic=diagnostic):
                exe = posix.validate_plist(runtime / bundle, name, identifier)
                check_arch(exe, platform)
                remaining.remove(exe.relative_to(runtime).as_posix())
                remaining.remove(bundle + "/Contents/Info.plist")
                remaining.discard(bundle + "/Contents/PkgInfo")
                remaining.discard(bundle + "/Contents/_CodeSignature/CodeResources")
    elif platform.startswith("linux"):
        check_arch(runtime / posix.APP, platform)
        check_arch(runtime / "libcef.so", platform)
        remaining.remove(posix.APP)
    else:
        check_arch(runtime / "taomni_browser.dll", platform)
        remaining.remove("taomni_browser.dll")
        require(hashlib.sha256(data).hexdigest().encode() in host.read_bytes(), "unbound ARM host")
    require(not remaining, f"unexpected CEF resources: {remaining}")
    print(f"Verified {platform} SDK, client and runtime inventory")


def check_signature(path, certificate):
    posix.signed(path)
    # Use the same fixed leaf fingerprint as the module host. A valid
    # nested signature from some other identity is insufficient.
    with tempfile.TemporaryDirectory() as folder:
        prefix = Path(folder).resolve() / "leaf"
        subprocess.run(["/usr/bin/codesign", "-d", f"--extract-certificates={prefix}", path],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        leaf = prefix.with_name("leaf0")
        posix.ordinary(leaf)
        require(hashlib.sha1(leaf.read_bytes()).hexdigest().upper() == certificate,
                "unrecognized nested browser signing identity")


def sign_macos(platform, payload, certificate, timestamp):
    """Sign nested images before their containers and hash only the final bytes."""
    require(platform in ("darwin-x86_64", "darwin-aarch64")
            and re.fullmatch("[0-9A-F]{40}", certificate)
            and timestamp in ("--timestamp", "--timestamp=none"), "invalid signing target")
    runtime = payload / "runtime"
    index = payload / "cef-index.json"
    posix.ordinary(index)
    unsigned = inventory(runtime, platform)
    require(unsigned == index.read_bytes(), "runtime changed between verification and signing")
    framework = runtime / posix.CEF_DIR
    codesign = ["/usr/bin/codesign", "--force", "--sign", certificate, "--options", "runtime", timestamp]
    for name, entry in json.loads(unsigned)["files"].items():
        if entry["executable"]:
            (runtime / name).chmod(0o755)
    with posix.framework_links(runtime):
        for library in sorted((framework / "Versions/A/Libraries").glob("*.dylib")):
            subprocess.run([*codesign, library], check=True)
            check_signature(library, certificate)
        subprocess.run([*codesign, framework], check=True)
        check_signature(framework, certificate)
        for diagnostic in (False, True):
            bundles = list(posix.mac_bundles(posix.RELEASE_IDENTIFIER, diagnostic=diagnostic))
            with posix.diagnostic_framework(runtime) if diagnostic else nullcontext():
                for bundle, name, identifier in reversed(bundles):
                    path = runtime / bundle
                    image = posix.validate_plist(path, name, identifier)
                    check_arch(image, platform)
                    # No diagnostic image can receive the hardened runtime device entitlements.
                    media = not diagnostic and name in (posix.APP, posix.APP + " Helper")
                    policy = Path(__file__).resolve().with_name("media.plist" if media else "jit.plist")
                    subprocess.run([*codesign, "--entitlements", policy, path], check=True)
                    check_signature(path, certificate)
    # Codesign rewrites executable bytes and creates CodeResources. Do not
    # seal the earlier uploaded index, or archive any reconstructed alias.
    signed = inventory(runtime, platform)
    require(signed != unsigned, "missing macOS signature changes")
    index.write_bytes(signed)


if __name__ == "__main__":
    mode, platform, directory, *options = sys.argv[1:]
    require(platform in SDKS and (not options or mode == "sign"), "unexpected runtime options")
    path = Path(directory).absolute()
    if mode == "sign":
        sign_macos(platform, path, *options)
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
