"""Build a reproducible Linux QA candidate from the offline SDK and local entries."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import qa_compiler
from distribution import (
    API, API_HASH, CHROMIUM, COMMIT, INDEX_SHA256, PIN, VERSION, canonical, digest, index_hash,
    layout, pinned_sdk, regular, require, verify_tree,
)
from runtime_image import CLIENT, EXECUTABLES, HOST, SYSTEM, check_machine, check_root, inspect_runtime


HERE = Path(__file__).resolve().parent
SOURCES = (
    "channel.h", "control_order.h", "launch_counts.h", "network_policy.h", "role_policy.h", "direct_service.h",
    "browser_options.h", "cef_handlers.h", "document_policy.h", "offline_requests.h",
    "wayland_policy.h", "wayland_window.h", "zygote_guard.h", "service_guard.h", "service_filter.h",
    "host.cc", "client.cc", "supervised_child.h", "service_proc.h", "qa_compiler.py",
    "build_candidate.py", "distribution.py", "runtime_image.py",
)
# ANGLE opens these two Linux ABI names for EGL and GLX respectively.
# Declare them on the QA client alone. Neither file is redistributed.
GRAPHICS = ("libEGL.so.1", "libGL.so.1")
CXX = qa_compiler.compiler(qa_compiler.BUNDLE)
CXX_ID = qa_compiler.identifier(CXX)
ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "SOURCE_DATE_EPOCH": "1796256000"}
FLAGS = (
    "-std=c++20", "-O2", "-Wall", "-Wextra", "-Werror", "-D_FORTIFY_SOURCE=3",
    "-fstack-protector-strong", "-fPIE", "-pie", "-Wl,-z,now,-z,relro,-z,noexecstack",
    "-Wl,--build-id=sha1", f"-DCEF_API_VERSION={API}",
)


@dataclass(frozen=True)
class Candidate:
    root: Path
    record: dict

    @property
    def runtime(self) -> Path:
        return self.root / "runtime"

    @property
    def files(self) -> dict:
        return self.record["files"]


def file_record(path: Path) -> dict:
    return {"bytes": regular(path).st_size, "sha256": digest(path)}


def graphics_inputs() -> dict:
    record = {}
    for name in GRAPHICS:
        target = (SYSTEM / name).resolve(strict=True)
        require(target.parent == SYSTEM and (target.name == name or target.name.startswith(name + ".")),
                "unexpected graphics library path")
        info = regular(target)
        require(info.st_uid == 0 and not info.st_mode & 0o022, "untrusted graphics library")
        check_machine(target)
        record[name] = {"target": target.name, **file_record(target)}
    return record


def check_graphics(images: dict) -> None:
    require(set(GRAPHICS) <= set(images[CLIENT]["needed"])
            and not set(GRAPHICS).intersection(images[HOST]["needed"]), "incorrect client graphics linkage")


def inputs() -> dict:
    require(qa_compiler.compiler(qa_compiler.BUNDLE) == CXX, "compiler changed")
    version = subprocess.check_output([CXX, "-dumpfullversion"], text=True, env=ENV).strip()
    require(version == "14.2.0", "unreviewed C++ compiler version")
    return {
        "format": "linux-cef-qa-v1", "platform": "linux-x86_64", "api": API, "apiHash": API_HASH,
        "cefVersion": VERSION, "cefCommit": COMMIT, "chromiumCommit": CHROMIUM,
        "sdk": {**vars(PIN), "inventorySha256": INDEX_SHA256},
        "sources": {name: digest(HERE / name) for name in SOURCES},
        "graphics": graphics_inputs(),
        "compiler": {"version": version, "options": list(FLAGS), "environment": ENV,
                     "tools": {CXX_ID: digest(Path(CXX)), "/usr/bin/ld": digest(Path("/usr/bin/ld")),
                               "/usr/bin/readelf": digest(Path("/usr/bin/readelf"))}},
    }


def compile_pair(cache: Path, stage: Path) -> dict:
    commands = {}
    for name, unit in ((HOST, "host.cc"), (CLIENT, "client.cc")):
        command = [CXX, *FLAGS, unit, "-o", str(stage / name)]
        if name == CLIENT:
            command += [
                "-I" + str(cache / "sdk"), "-L" + str(cache / "sdk" / "Release"),
                "-Wl,--enable-new-dtags,-rpath,$ORIGIN", "-lcef",
                # ANGLE uses runtime lookups, so there is no static symbol
                # reference. Scope the linker state to these two SONAMEs.
                "-Wl,--push-state,--no-as-needed", *(str(SYSTEM / name) for name in GRAPHICS),
                "-Wl,--pop-state",
            ]
        print("Compiling", unit, flush=True)
        subprocess.run(command, check=True, env=ENV, cwd=HERE, timeout=600)
        commands[name] = [word.replace(CXX, CXX_ID).replace(str(stage), "$STAGE").replace(str(cache), "$CACHE")
                          for word in command]
        (stage / name).chmod(0o500)
    return commands


def build(cache: Path) -> Candidate:
    cache = cache.absolute()
    check_root(cache, executable=True)
    sdk = pinned_sdk(cache)
    sources = layout(sdk)
    files = {name: sdk[origin] for name, origin in sources.items()}
    required = sum(entry["bytes"] for entry in files.values())
    check_root(cache, executable=True, needed=required + 64 * 1024**2)
    identity = inputs()
    with tempfile.TemporaryDirectory(dir=cache, prefix=".candidate-") as temp:
        stage = Path(temp)
        root = stage / "runtime"
        root.mkdir(mode=0o700)
        commands = compile_pair(cache, root)
        for name in EXECUTABLES:
            files[name] = file_record(root / name)
        for name, source in sources.items():
            destination = root / name
            destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            shutil.copyfile(cache / "sdk" / source, destination, follow_symlinks=False)
            destination.chmod(0o400)
        verify_tree(root, files)
        require(inputs() == identity, "source changed during build")
        # Catch an SDK header change even if the generated files still look plausible.
        pinned_sdk(cache)
        record = {**identity, "commands": commands, "files": files, "images": inspect_runtime(root)}
        check_graphics(record["images"])
        with (stage / "qa-inventory.json").open("xb") as out:
            out.write(canonical(record))
        target = cache / ("candidate-" + index_hash(record)[:20])
        if not os.path.lexists(target):
            stage.rename(target)
        result = Candidate(target, record)
        validate(result)
        return result


def validate(candidate: Candidate) -> None:
    check_root(candidate.root, executable=True)
    check_root(candidate.runtime, executable=True)
    active = inputs()
    require(all(candidate.record[key] == value for key, value in active.items()), "stale build")
    inventory = candidate.root / "qa-inventory.json"
    require(regular(inventory).st_size <= 1024**2 and inventory.read_bytes() == canonical(candidate.record),
            "candidate inventory changed")
    verify_tree(candidate.runtime, candidate.files)
    require(inspect_runtime(candidate.runtime) == candidate.record["images"], "dynamic table changed")
    check_graphics(candidate.record["images"])


def summary(candidate: Candidate) -> dict:
    return {
        "candidate": candidate.root.name, "inventorySha256": index_hash(candidate.record),
        "files": len(candidate.files), "bytes": sum(row["bytes"] for row in candidate.files.values()),
        "images": {name: {"sha256": candidate.files[name]["sha256"], "glibc": row["glibc"]}
                   for name, row in candidate.record["images"].items()},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    print(json.dumps(summary(build(parser.parse_args().cache)), sort_keys=True, indent=2))
