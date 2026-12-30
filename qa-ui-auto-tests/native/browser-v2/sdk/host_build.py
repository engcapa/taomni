"""Build the Linux QA host with the same locked plugin SDK as Taomni.

This is a disposable executable. It never becomes a workspace target,
catalog entry, release binary or part of the ordinary CEF control package.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
LINUX = HERE.parent / "linux"
sys.path.insert(0, str(LINUX))

from distribution import canonical, digest, regular, require
from runtime_image import HOST, check_root, inspect_image

CARGO = ROOT / "src-tauri"
CRATES = ("libc", "serde_json", "taomni_plugin_api", "taomni_plugin_sdk")
RUST = "1.94.0"
TARGET = "x86_64-unknown-linux-gnu"


def tool(name: str) -> Path:
    path = Path(subprocess.check_output(["rustup", "which", "--toolchain", RUST, name],
                                        text=True, timeout=20).strip())
    info = regular(path)
    require(path.is_absolute() and path.name == name and path.resolve() == path
            and info.st_uid in (0, os.getuid()) and not info.st_mode & 0o022,
            "unexpected Rust executable")
    return path


def environment(target: Path) -> dict:
    rustc = tool("rustc")
    home = Path(os.environ["CARGO_HOME"])
    require(home.is_absolute() and home.resolve() == home and home.is_dir(), "unexpected Cargo home")
    flags = [f"--remap-path-prefix={src}={dest}" for src, dest in
             ((ROOT, "/qa/source"), (home, "/qa/cargo"), (target, "/qa/target"))]
    return {"PATH": f"{rustc.parent}:/usr/bin:/bin", "LC_ALL": "C", "CARGO_HOME": str(home),
            "CARGO_NET_OFFLINE": "true", "CARGO_BUILD_JOBS": "2", "CARGO_INCREMENTAL": "0",
            "CARGO_PROFILE_RELEASE_LTO": "false", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16",
            "CARGO_PROFILE_RELEASE_OPT_LEVEL": "2", "CARGO_TARGET_DIR": str(target),
            "SOURCE_DATE_EPOCH": "1796256000", "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}


def select(output: bytes, target: Path) -> dict[str, Path]:
    libs = {}
    for line in output.splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact" or item["target"]["name"] not in CRATES:
            continue
        name = item["target"]["name"]
        for value in item["filenames"]:
            path = Path(value)
            if path.suffix != ".rlib":
                continue
            if name.startswith("taomni_"):
                require(Path(item["manifest_path"]) == CARGO / "crates" / name.replace("_", "-") / "Cargo.toml",
                        "unexpected SDK source")
            if name == "taomni_plugin_sdk":
                # Cargo emits the top-level archive for the selected package.
                # Bind it to the single hard link in the dependency directory.
                require(path == target / "release/libtaomni_plugin_sdk.rlib"
                        and path.resolve() == path and stat.S_ISREG(path.lstat().st_mode)
                        and path.lstat().st_nlink == 2, "wrong SDK library path")
                links = [p for p in (target / "release/deps").glob("libtaomni_plugin_sdk-*.rlib")
                         if p.samefile(path)]
                require(len(links) == 1, "unknown SDK artifact")
                path = links[0]
            require(name not in libs and path.resolve() == path
                    and path.parent == target / "release/deps"
                    and re.fullmatch(r"lib" + name + r"-[a-f0-9]{16}\.rlib", path.name)
                    and stat.S_ISREG(path.lstat().st_mode) and path.lstat().st_uid == os.getuid()
                    and path.lstat().st_nlink == (2 if name == "taomni_plugin_sdk" else 1)
                    and not path.lstat().st_mode & 0o022, "ambiguous SDK dependency")
            libs[name] = path
    require(libs.keys() == set(CRATES), "incomplete plugin SDK build")
    return libs


def libraries(target: Path, env: dict) -> dict[str, Path]:
    output = subprocess.check_output([tool("cargo"), "build", "--locked", "--offline", "--release",
                                      "-p", "taomni-plugin-sdk", "--message-format=json"],
                                     env=env, cwd=CARGO, timeout=1800)
    return select(output, target)


def source_inputs() -> dict:
    files = [ROOT / ".cargo/config.toml", CARGO / "Cargo.toml", CARGO / "Cargo.lock",
             HERE.parent / "owner/isolated.rs", HERE / "host_build.py"]
    files.extend(HERE.glob("*.rs"))
    for name in ("taomni-plugin-sdk", "taomni-plugin-api", "taomni-plugin-stream",
                 "taomni-profile-locks", "taomni-sqlite-snapshot"):
        crate = CARGO / "crates" / name
        files.append(crate / "Cargo.toml")
        files.extend((crate / "src").rglob("*.rs"))
    return {str(file.relative_to(ROOT)): digest(file) for file in sorted(files)}


def build(target: Path, out: Path, tests: bool, *, windowless: Path | None = None,
          cpu_view: bool = False) -> None:
    require(not cpu_view or windowless is not None, "the CPU compositor requires its own windowless entry")
    check_root(target, executable=True)
    out.mkdir(mode=0o700)
    check_root(out, executable=True)
    inputs = source_inputs()
    env = environment(target)
    version = subprocess.check_output([tool("rustc"), "-vV"], text=True, timeout=20, env=env)
    require("release: " + RUST + "\n" in version and "host: " + TARGET + "\n" in version,
            "not the pinned Linux Rust toolchain")
    libs = libraries(target, env)
    hashes = {k: digest(v) for k, v in libs.items()}
    result = out / HOST
    flags = ["--edition=2024", "--crate-name=taomni_cef_host_qa", "-Copt-level=2",
             "-Cstrip=debuginfo", "-Crelro-level=full", "-Coverflow-checks=yes", "-Dwarnings"]
    if windowless is not None:
        flags.extend(["--cfg", "qa_windowless"])
        if cpu_view:
            flags.extend(["--cfg", "qa_cpu_view"])
    args = [tool("rustc"), *flags, *env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f"),
            "-Ldependency=" + str(target / "release/deps")]
    for name, file in libs.items():
        args.extend(["--extern", f"{name}={file}"])
    if tests:
        args.append("--test")
    subprocess.run([*args, HERE / "main.rs", "-o", result], check=True, env=env, cwd=HERE, timeout=300)
    require(inputs == source_inputs() and hashes == {k: digest(v) for k, v in libs.items()},
            "changed SDK inputs")
    result.chmod(0o500)
    if tests:
        subprocess.run([result], check=True, env=env, timeout=45)
        return
    record = {"sources": inputs, "archives": hashes, "version": version, "flags": flags,
              "tools": {name: digest(tool(name)) for name in ("cargo", "rustc")},
              "image": inspect_image(result), "bytes": regular(result).st_size, "sha256": digest(result)}
    if windowless is not None:
        import windowless_build
        record["windowless"] = windowless_build.build(windowless, out, cpu_view=cpu_view)
    with (out / "host.json").open("xb") as stream:
        stream.write(canonical(record))
    print(record["sha256"], record["bytes"])


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--test", action="store_true")
    parser.add_argument("--windowless", type=Path, help="Separate CEF cache for the OSR comparison")
    parser.add_argument("--cpu-view", action="store_true", help="Isolated OSR software compositor control")
    args = parser.parse_args()
    build(args.target, args.output, args.test, windowless=args.windowless, cpu_view=args.cpu_view)
