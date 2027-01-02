"""Build one native CEF client from a content-addressed vendor SDK.

The comparison build emits the candidate hashes independently. It does not
change the public Windows signer, ship an installer or trust an unpinned SDK.
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
MODULE = ROOT / "src-tauri/plugins/tao-browser"
sys.path.insert(0, str(MODULE / "packaging"))
sys.path.insert(0, str(HERE.parent / "surface"))
import posix_runtime
import sdk as vendor
from posix_runtime import canonical, digest, ordinary, require


def current() -> str:
    key = (platform.system(), platform.machine().lower())
    return {
        ("Windows", "amd64"): "windows-x86_64",
        ("Linux", "x86_64"): "linux-x86_64",
        ("Darwin", "arm64"): "darwin-aarch64",
        ("Darwin", "x86_64"): "darwin-x86_64",
    }[key]


def download(cache: Path, name: str, size: int, sha: str) -> None:
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    dest = cache / name
    if not dest.exists():
        partial = cache / (name + ".part")
        for _ in range(3):
            if partial.exists():
                ordinary(partial)
                require(partial.stat().st_size <= size, "unexpected partial SDK")
            if partial.exists() and partial.stat().st_size == size:
                break
            cmd = ["curl.exe" if os.name == "nt" else "curl", "--fail", "-Ss",
                   "--proto", "=https", "--max-filesize", str(size),
                   "--connect-timeout", "20", "--max-time", "1200", "--continue-at", "-",
                   "--output", str(partial), "https://cef-builds.spotifycdn.com/" + quote(name)]
            result = subprocess.run(cmd)
            if result.returncode == 0:
                break
            if result.returncode in (33, 36):
                # No byte-range support. Only restart the unverified partial.
                print("Server declined Range. Restarting the SDK download.", flush=True)
                partial.unlink(missing_ok=True)
        ordinary(partial)
        require(partial.stat().st_size == size and digest(partial) == sha, "untrusted SDK download")
        partial.replace(dest)
    ordinary(dest)
    require(dest.stat().st_size == size and digest(dest) == sha, "wrong cached SDK")


def sign_adhoc(app: Path, *, diagnostic=False) -> None:
    """Sign only the isolated comparison bundle. Do not change system trust."""
    frameworks = app / "Contents/Frameworks"
    framework = frameworks / (posix_runtime.FRAMEWORK + ".framework")
    libraries = framework / "Versions/A/Libraries"
    sdk = [] if diagnostic else [*sorted(libraries.glob("*.dylib")), framework]
    for path in [*sdk, *sorted(frameworks.glob("*.app")), app]:
        subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none",
                        str(path)], check=True)


def windows(cache: Path, root: Path, dock: bool, probe: bool = False, media: bool = False,
            module: Path = MODULE) -> tuple[bytes, dict]:
    spec = importlib.util.spec_from_file_location("tao_runtime",
        ROOT / ".github/actions/tao-browser-runtime/build.py")
    action = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(action)
    pin = action.SDK
    download(cache, pin.filename, pin.size, pin.digest)
    sdk, runtime, objects = root / "sdk", root / "runtime", root / "objects"
    action.extract(cache, sdk, runtime)
    args = [
        "-DUSE_INSTALLER=OFF", "-DUSE_ATL=OFF", "-DCMAKE_CXX_COMPILER=cl.exe",
        "-DCMAKE_C_COMPILER=cl.exe", "-DTAO_WINDOWS_CANDIDATE=ON",
    ]
    env = os.environ.copy()
    env["_CL_"] = (rf'/experimental:deterministic "/pathmap:{sdk}=X:\cef" '
                   rf'"/pathmap:{module / "native"}=X:\tao-browser" '
                   rf'"/pathmap:{objects}=X:\build"')
    compile_client(sdk, objects, args, dock, env, probe, media, module)
    client = runtime / "taomni_browser.dll"
    shutil.copyfile(objects / client.name, client)
    files, index = {}, {}
    for path in sorted(runtime.rglob("*")):
        require(not path.is_symlink(), "indirect Windows payload")
        if path.is_dir():
            continue
        ordinary(path)
        name = path.relative_to(runtime).as_posix()
        files[name] = (path, name.endswith(".exe"))
        index[name] = {"bytes": path.stat().st_size, "sha256": digest(path)}
    require(len(files) == 236, "wrong SDK member count")
    names = hashlib.sha256("\n".join(sorted(files)).encode()).hexdigest()
    require(names == "7ca2d707e2876a033c4fbfb3f468790e79873529a23e7cda208ff0a1a337ddb6",
            "wrong Windows SDK file set")
    raw = json.dumps({"cef": "158.0.7", "files": index}, separators=(",", ":"), sort_keys=True).encode()
    # These candidate hashes are evidence for an independent pin review.
    # A changed output cannot satisfy the existing release verification.
    material = "".join(f"{index[n]['sha256']}  runtime/{n}\n" for n in sorted(index))
    print("CEF client SHA256", digest(client), flush=True)
    print("CEF release tree SHA256", hashlib.sha256(material.encode()).hexdigest(), flush=True)
    print("CEF public index SHA256", hashlib.sha256(raw).hexdigest(), flush=True)
    return raw, files


def compile_client(sdk: Path, objects: Path, args: list[str], dock: bool, env: dict, probe: bool, media: bool,
                   module: Path = MODULE) -> None:
    subprocess.run([
        "cmake", "-G", "Ninja", "-S", str(module / "native"), "-B", str(objects),
        f"-DCEF_ROOT={sdk}", "-DCMAKE_BUILD_TYPE=Release", "-DUSE_SANDBOX=ON",
        "-DTAO_QA_MEDIA_SOURCE=" + ("ON" if media else "OFF"),
        "-DTAO_QA_FAILURE_PROBES=" + ("ON" if probe else "OFF"),
        "-DTAO_VIEWS_DOCK_PROTOTYPE=" + ("ON" if dock else "OFF"), *args,
    ], check=True)
    subprocess.run(["cmake", "--build", str(objects), "--parallel", str(min(8, os.cpu_count() or 2))],
                   check=True, env=env)


def posix_compilers(target: str, stock: bool, *, media: bool = False) -> list[str]:
    # Match the release toolchain in tao-browser-runtime/portable.py on
    # the dedicated Jammy runner. Local and private SDK recipes stay intact.
    require(not (media and stock), "Synthetic media cannot use the stock comparison identity")
    group = "linux-synthetic" if media else "linux-stock" if stock else "linux-controlled"
    if not media and not stock and os.getenv("QA_GROUP") == "linux-public-h3":
        group = "linux-public-h3"
    hosted_vendor = (target == "linux-x86_64" and os.getenv("QA_GROUP") == group
                    and os.getenv("GITHUB_ACTIONS") == "true" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted")
    cxx, cc = ("g++-12", "gcc-12") if hosted_vendor else ("clang++", "clang")
    return [f"-DCMAKE_CXX_COMPILER={cxx}", f"-DCMAKE_C_COMPILER={cc}"]


def prepare(cache: Path, root: Path, dock: bool, probe: bool = False, media: bool = False, kit=None,
            *, relay=False, stock=False, local_drm="") -> tuple[bytes, dict]:
    target = current()
    require(root.resolve() == root and cache.resolve() == cache and not root.exists(),
            "use an empty, canonical runtime directory")
    if local_drm:
        from linux_drm import snapshot
        require(stock and target == "linux-x86_64" and not (kit or relay or probe or media or dock)
                and local_drm == snapshot(), "Invalid local stock DRM proof")
    root.mkdir(mode=0o700, parents=True)
    require(not kit or target == "linux-x86_64", "Namespace kit requires Linux x64")
    require(not relay or (not (kit or dock or probe or media) and not target.startswith("windows")),
            "Relay requires an unmodified POSIX engine")
    if target.startswith("windows"):
        return windows(cache, root, dock, probe, media)
    slug = {"linux-x86_64": "linux64", "darwin-x86_64": "macosx64",
            "darwin-aarch64": "macosarm64"}[target]
    require(posix_runtime.CEF == vendor.VERSION, "unreviewed SDK change")
    download(cache, f"cef_binary_{vendor.VERSION}_{slug}_minimal.tar.bz2", *vendor.PINS[slug])
    sdk = vendor.extract(cache, slug, root / "input", headers=False)
    objects = root / "objects"
    args = ["-DTAO_POSIX_CANDIDATE=ON", *posix_compilers(target, stock, media=media)]
    if target.startswith("darwin"):
        args.append("-DCMAKE_OSX_ARCHITECTURES=" + platform.machine())
    if relay:
        args.append("-DTAO_QA_RELAY_ONLY=ON")
    elif target == "linux-x86_64" and not kit:
        args.extend(["-DTAO_LINUX_STOCK_COMPARISON=ON", "-DTAO_LOCAL_DRM=" + local_drm])
    if kit:
        args.extend(kit.assemble(sdk))
    compile_client(sdk, objects, args, dock, os.environ.copy(), probe, media)
    if target.startswith("darwin"):
        output = objects / "Release"
        sign_adhoc(output / posix_runtime.APP_DIR)
        # Both apps use exactly one signed framework. Do not seal a second
        # ad-hoc SDK, since the archive only carries the first one.
        with posix_runtime.diagnostic_framework(output):
            sign_adhoc(output / posix_runtime.DIAGNOSTIC / posix_runtime.APP_DIR, diagnostic=True)
    raw, files = posix_runtime.inventory(sdk, objects / "Release", target)
    if kit:
        kit.confirm(raw)
    return raw, files


def inventory(raw: bytes, files: dict, ports: dict | None = None) -> tuple[bytes, str]:
    record = json.loads(raw)
    require(set(record["files"]) == set(files), "runtime inventory mismatch")
    if ports is not None:
        require(current() == "windows-x86_64" and set(ports) == {"site", "proxy", "tls", "reject"}
                and len(set(ports.values())) == 4 and all(1024 <= p < 65536 for p in ports.values()),
                "signed loopback endpoints require the Windows workbench")
        record.update(ports)
        raw = canonical(record)
    return raw, hashlib.sha256(raw).hexdigest()
