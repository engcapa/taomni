"""Build one disposable Windows candidate from the pinned, local minimal SDK.

Requires an x64 Visual Studio developer shell. No network, certificate import,
release key or installed application is needed. This file never starts CEF.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile

PROJECT = Path(__file__).resolve().parent
ROOT = PROJECT.parents[3]
WORK = ROOT / "qa-ui-auto-report/_local/bv2-cef-qa"
sys.path.insert(0, str(ROOT / "qa-ui-auto-tests/native/runbooks"))
from verify_cef_catalog_windows import NO_WINDOW, check_tree, file_digest, publish_verified
from verify_cef_windows import (
    COMPARISON, NOTICES, PINS, SANDBOX_HASH, VERSION, WINDOWS_SDK,
    check_distribution, inspect, notices, relative, require,
)

PIN = PINS["minimal"]
EXE = "taomni_cef_qa.exe"
HOST = "taomni_cef_host_qa.exe"
CLIENT = "taomni_cef_qa.dll"
VENDOR = "d3dcompiler_47.dll"
QA_IMAGES = {
    EXE, HOST, CLIENT, "chrome_elf.dll", "libcef.dll", "dxcompiler.dll",
    "vk_swiftshader.dll", "vulkan-1.dll",
}
RELEASE = {
    "bootstrap.exe", "chrome_elf.dll", "libcef.dll", VENDOR, "dxcompiler.dll",
    "vk_swiftshader.dll", "vulkan-1.dll", "vk_swiftshader_icd.json",
    "v8_context_snapshot.bin",
}
NEEDED = {
    "resources.pak", "icudtl.dat", "chrome_100_percent.pak", "chrome_200_percent.pak",
    "locales/en-US.pak", "locales/zh-CN.pak", *NOTICES,
}
SDK_FILES = {"Release/libcef.lib", "CMakeLists.txt", "README.txt", "LICENSE.txt"}


def runtime_map(files: dict) -> dict[str, str]:
    """Keep one bootstrap, all CEF data, licenses and locales, no SDK."""
    mapping = {}
    seen = set()
    for name in files:
        relative(name, "")
        if name in NOTICES:
            target = name
        elif name.startswith("Resources/"):
            target = name.removeprefix("Resources/")
        elif name.startswith("Release/"):
            target = name.removeprefix("Release/")
            if target in {"libcef.lib", "bootstrapc.exe"}:
                continue
            require(target in RELEASE, "unknown release file")
            if target == "bootstrap.exe":
                target = EXE
        else:
            continue
        require(target.casefold() not in seen, "payload path collision")
        require(not target.lower().endswith((".dll", ".exe", ".lib"))
                or (name.startswith("Release/") and target != CLIENT),
                "unexpected executable or build input")
        mapping[name] = target
        seen.add(target.casefold())
    require(NEEDED <= set(mapping.values()), "missing notice or resource")
    require(all("Release/" + name in mapping for name in RELEASE), "missing helper or library")
    return mapping


def distribution(record: dict) -> str:
    version = record.get("cef")
    require(isinstance(version, str) and version in WINDOWS_SDK
            and record.get("distributionSha256") == WINDOWS_SDK[version].digest, "unexpected distribution")
    return version


def bootstrap(version: str) -> str:
    return "bootstrap " + version + " " + SANDBOX_HASH[version]


def extract(cache: Path, sdk: Path, runtime: Path, *, version: str = VERSION) -> tuple[dict, dict]:
    pin = WINDOWS_SDK[version]
    files, metadata = inspect(cache, pin)
    check_distribution("minimal", files, metadata, version=version)
    mapping = runtime_map(files)
    payload = {dest: files[name] for name, dest in mapping.items()}
    kit = {name: entry for name, entry in files.items()
           if name in SDK_FILES or name.startswith(("cmake/", "include/", "libcef_dll/"))}
    sdk.mkdir()
    runtime.mkdir()
    require(shutil.disk_usage(runtime).free >= 4 * 1024**3,
            "insufficient space for build, package, snapshot, staged tree and proof")
    with (cache / pin.filename).open("rb") as source:
        require(hashlib.file_digest(source, "sha256").hexdigest() == pin.digest,
                "archive changed after initial verification")
        source.seek(0)
        with tarfile.open(fileobj=source, mode="r|*") as archive:
            for member in archive:
                if member.isdir():
                    continue
                name = relative(member.name, pin.root)
                require(member.isfile() and not member.issparse() and name in files
                        and member.size == files[name]["bytes"], "unexpected SDK entry")
                targets = []
                if name in kit:
                    targets.append(sdk / name)
                if name in mapping:
                    targets.append(runtime / mapping[name])
                if not targets:
                    continue
                for target in targets:
                    target.parent.mkdir(exist_ok=True, parents=True)
                    require(target.resolve() == target, "linked staging destination")
                with archive.extractfile(member) as data, targets[0].open("xb") as out:
                    shutil.copyfileobj(data, out)
                for target in targets[1:]:
                    with targets[0].open("rb") as src, target.open("xb") as out:
                        shutil.copyfileobj(src, out)
    check_tree(sdk, kit)
    header = (sdk / "include/cef_version.h").read_text("utf-8").splitlines()
    require(f'#define CEF_VERSION "{version}"' in header
            and f'#define CEF_SANDBOX_COMPAT_HASH "{SANDBOX_HASH[version]}"' in header,
            "unexpected SDK bootstrap identity")
    check_tree(runtime, payload)
    return kit, payload


def check_bootstrap(path: Path) -> None:
    with path.open("rb") as stream:
        header = stream.read(64)
        require(len(header) == 64 and header[:2] == b"MZ", "invalid bootstrap")
        offset = struct.unpack_from("<I", header, 60)[0]
        require(64 <= offset <= path.stat().st_size - 96, "invalid bootstrap offset")
        stream.seek(offset)
        pe = stream.read(96)
        require(pe[:4] == b"PE\0\0" and struct.unpack_from("<H", pe, 4)[0] == 0x8664,
                "bootstrap is not Windows x64")
        length, flags, magic = struct.unpack_from("<HHH", pe, 20)
        require(72 <= length <= path.stat().st_size - offset - 24 and flags & 0x2002 == 2
                and magic == 0x20B and struct.unpack_from("<H", pe, 92)[0] == 2,
                "expected PE32+ Windows GUI application")


def identity(path: Path) -> dict:
    return {"bytes": path.stat().st_size, "sha256": file_digest(path)}


def compile_client(sdk: Path, build: Path, *, link_version: str | None = None,
                   signed_engine: bool = False) -> tuple[Path, Path]:
    log = build.parent / "compile.log"
    link_flags = ["-DTAO_SIGNED_ENGINE=ON"] if signed_engine else []
    if link_version is not None:
        require(link_version in WINDOWS_SDK, "unverified link SDK")
        link_flags = ["-DTAO_CHECK_ENGINE_LINK=ON", f"-DTAO_CEF_API={link_version.split('.')[0]}00"]
    commands = [
        ["cmake", "-G", "Ninja", "-S", str(PROJECT), "-B", str(build), f"-DCEF_ROOT={sdk}",
         "-DCMAKE_BUILD_TYPE=Release", "-DUSE_SANDBOX=ON", "-DUSE_INSTALLER=OFF",
         "-DUSE_ATL=OFF", "-DCMAKE_CXX_COMPILER=cl.exe", "-DCMAKE_C_COMPILER=cl.exe", *link_flags],
        ["cmake", "--build", str(build), "--parallel", "12"],
        ["ctest", "--test-dir", str(build), "--output-on-failure", "--no-tests=error"],
    ]
    with log.open("xb") as output:
        for command in commands:
            subprocess.run(command, check=True, timeout=900, stdout=output, stderr=subprocess.STDOUT,
                           creationflags=NO_WINDOW)
    host = build / HOST
    check_bootstrap(host)
    check_host_imports(host)
    return build / CLIENT, host


def check_host_imports(host: Path) -> None:
    """Require the comparison supervisor to remain independent of the engine."""
    result = subprocess.run(["dumpbin.exe", "/DEPENDENTS", str(host)], check=True,
                            timeout=45, stdout=subprocess.PIPE, creationflags=NO_WINDOW)
    imports = {line.strip().lower() for line in result.stdout.splitlines()
               if line.strip().lower().endswith(b".dll")}
    require(imports == {b"bcrypt.dll", b"wintrust.dll", b"shell32.dll", b"kernel32.dll"},
            "unexpected comparison host DLL imports")


def authenticode(runtime: Path, pin: str | None = None, *, trusted: bool = False) -> dict:
    shell = Path(os.environ["ProgramFiles"]) / "PowerShell/7/pwsh.exe"
    args = [str(shell), "-NoProfile", "-NonInteractive", "-File", str(PROJECT / "sign-qa.ps1"),
            "-Runtime", str(runtime)]
    if pin is not None:
        require(len(pin) == 64 and len(bytes.fromhex(pin)) == 32, "invalid QA certificate pin")
        args += ["-VerifyPin", pin]
    if trusted:
        require(pin is not None, "an independent QA pin is required")
        args += ["-RequireWindowsTrust"]
    result = subprocess.run(args, check=True, stdout=subprocess.PIPE, timeout=180, creationflags=NO_WINDOW)
    observation = json.loads(result.stdout)
    require(set(observation["qaImages"]) == QA_IMAGES and observation["microsoftImage"] == VENDOR,
            "unexpected signing inventory")
    require(pin is None or pin == observation["certificateSha256"], "QA identity changed")
    return observation


def stage_payload(runtime: Path, payload: dict, client: Path, host: Path) -> dict:
    check_tree(runtime, payload)
    payload = dict(payload)
    for path, name in ((client, CLIENT), (host, HOST)):
        require(path.name == name and path.resolve() == path and path.is_file()
                and path.stat().st_nlink == 1, "missing or redirected application output")
        payload[name] = identity(path)
        with path.open("rb") as source, (runtime / name).open("xb") as target:
            shutil.copyfileobj(source, target)
    check_bootstrap(runtime / HOST)
    check_tree(runtime, payload)
    check_bootstrap(runtime / EXE)
    return payload


def sign_payload(runtime: Path, payload: dict, client: Path, host: Path) -> tuple[dict, dict]:
    payload = stage_payload(runtime, payload, client, host)
    proof = authenticode(runtime)
    signed = {name: identity(runtime / name) if name in QA_IMAGES else original
              for name, original in payload.items()}
    require(all(signed[name] != payload[name] for name in QA_IMAGES), "unsigned output")
    check_tree(runtime, signed)
    check_bootstrap(runtime / EXE)
    return signed, proof


def compile_only(cache: Path, version: str) -> None:
    """Build and unit-test the wrapper against one archive without signing or launching CEF."""
    WORK.mkdir(exist_ok=True, parents=True)
    require(WORK.resolve() == WORK, "linked QA build root")
    with tempfile.TemporaryDirectory(dir=WORK, prefix="sdk-check-") as directory:
        work = Path(directory)
        sdk, runtime = work / "sdk", work / "runtime"
        kit, payload = extract(cache, sdk, runtime, version=version)
        try:
            client, host = compile_client(sdk, work / "build", link_version=version)
        finally:
            if (work / "compile.log").is_file():
                print((work / "compile.log").read_text("utf-8", errors="replace")[-5000:])
        check_tree(sdk, kit)
        check_tree(runtime, payload)
        print(json.dumps({"cef": version, "distributionSha256": WINDOWS_SDK[version].digest,
                          "client": identity(client), "host": identity(host), "signed": False,
                          "engineLink": identity(work / "build" / "tao_engine_check.dll"),
                          "engineStarted": False}))


def source_files(project: Path):
    # Keep the source map flat for older readers. Reject a collision instead
    # of allowing a shared header to hide a change to a Windows source.
    native = project.parents[3] / "src-tauri/plugins/tao-browser/native"
    files = [*project.iterdir(), *(project.parent / "surface").glob("qa_*.h"),
             *native.glob("*.cc"), *native.glob("*.h"),
             *(project.parent / "surface").glob("command_test.cc"),
             *(project.parent / "surface").glob("bridge*.py")]
    require(len({p.name.casefold() for p in files}) == len(files), "ambiguous shared source")
    return files


def build_candidate(cache: Path, *, version: str = VERSION) -> Path:
    require(sys.platform == "win32", "Windows SDK and x64 MSVC required")
    WORK.mkdir(exist_ok=True, parents=True)
    require(WORK.resolve() == WORK, "linked QA build root")
    candidate = WORK / ("candidate-" + secrets.token_hex(8))
    candidate.mkdir()
    stage = candidate / "staging"
    stage.mkdir()
    runtime = stage / "runtime"
    with tempfile.TemporaryDirectory(dir=candidate, prefix="compile-") as tmp:
        work = Path(tmp)
        sdk = work / "sdk"
        kit, original = extract(cache, sdk, runtime, version=version)
        client, host = compile_client(sdk, work / "build", signed_engine=version == VERSION)
        check_tree(sdk, kit)
        signed, proof = sign_payload(runtime, original, client, host)
        build, host_build = identity(client), identity(host)
        shutil.copyfile(work / "compile.log", candidate / "compile.log")
    tree = {"runtime/" + name: entry for name, entry in signed.items()}
    target = candidate / "payload"
    publish_verified(stage, target, tree)
    authenticode(target / "runtime", proof["certificateSha256"])
    receipt = {
        "platform": "windows-x86_64", "cef": version, "distributionSha256": WINDOWS_SDK[version].digest,
        "clientBeforeSigning": build, "hostBeforeSigning": host_build,
        "signing": proof, "inventory": tree,
        "sources": {path.name: file_digest(path) for path in source_files(PROJECT)
                    if path.is_file() and path.suffix in {".cc", ".h", ".cs", ".ps1", ".txt", ".py"}},
    }
    (candidate / "build.json").write_text(json.dumps(receipt, sort_keys=True, indent=2), "utf-8")
    return candidate


def read_candidate(candidate: Path, expected: str) -> dict:
    require(candidate.parent == WORK and candidate.resolve() == candidate,
            "candidate must be inside the local QA build root")
    receipt = candidate / "build.json"
    require(receipt.stat().st_size <= 1024 * 1024, "oversized build receipt")
    raw = receipt.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == expected, "unexpected build receipt")
    record = json.loads(raw)
    require(record["platform"] == "windows-x86_64", "unexpected distribution")
    require("purpose" not in record and isinstance(record.get("signing"), dict),
            "a signed candidate receipt is required")
    distribution(record)
    root = candidate / "payload"
    check_tree(root, record["inventory"])
    check_bootstrap(root / "runtime" / EXE)
    check_bootstrap(root / "runtime" / HOST)
    proof = record["signing"]
    require(authenticode(root / "runtime", proof["certificateSha256"]) == proof,
            "reopened signing identity mismatch")
    return record


def check_rejections(candidate: Path, record: dict) -> dict:
    """Use fresh copies and require the specific errors from Windows."""
    runtime = candidate / "payload/runtime"
    pin = record["signing"]["certificateSha256"]
    shell = Path(os.environ["ProgramFiles"]) / "PowerShell/7/pwsh.exe"
    observed = {}
    with tempfile.TemporaryDirectory(dir=candidate, prefix="controls-") as directory:
        root = Path(directory)
        for name in (EXE, VENDOR):
            shutil.copyfile(runtime / name, root / name)
        for label, bad_pin, reason in [
            ("differentIdentity", "0" * 64, "Unexpected QA code-signing identity"),
            ("damagedImage", pin, "80096010"),
        ]:
            if label == "damagedImage":
                with (root / EXE).open("r+b") as image:
                    image.seek(0x2000)
                    byte = image.read(1)
                    image.seek(-1, 1)
                    image.write(bytes([byte[0] ^ 1]))
            result = subprocess.run(
                [str(shell), "-NoProfile", "-NonInteractive", "-File", str(PROJECT / "sign-qa.ps1"),
                 "-Runtime", str(root), "-VerifyPin", bad_pin],
                capture_output=True, timeout=120, creationflags=NO_WINDOW,
            )
            require(result.returncode == 1 and reason.encode() in result.stderr,
                    "unexpected negative-control result: " + label)
            observed[label] = reason
    check_tree(candidate / "payload", record["inventory"])
    require(authenticode(runtime, pin) == record["signing"], "original signature changed")
    return observed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--cef", choices=["158", "156"], default="158")
    parser.add_argument("--compile-only", action="store_true", help=compile_only.__doc__)
    args = parser.parse_args()
    version = VERSION if args.cef == "158" else COMPARISON
    cache = args.cache.resolve(strict=True)
    if args.compile_only:
        compile_only(cache, version)
    else:
        output = build_candidate(cache, version=version)
        print(output, file_digest(output / "build.json"))
