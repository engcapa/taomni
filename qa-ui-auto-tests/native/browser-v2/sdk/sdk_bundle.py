"""A distinct signed archive with the SDK supervisor and an unchanged CEF client.

Do not feed this to the ordinary launch matrix or assume any of its old
pins. Changing the Rust host also changes the inventory and package digest.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shutil
import stat
import tempfile
import time

import host_build
from build_candidate import Candidate, check_graphics, file_record
from distribution import canonical, digest, index_hash, regular, require, verify_tree
from installer_binary import Installer
from runtime_image import HOST, check_root, inspect_image, inspect_runtime
import runtime_tree
from signed_package import (PREFIX, PROFILE, REVIEWED, ROOT, SDK, Signer, _archive,
                            check_version, private_directory, reviewed_candidate)


INVENTORY = "e16cd88bfdaae2486ec6b0e34dd91f4463fcdb235822ee5744d7fd47e79fd23d"
ARCHIVE = "73813ccb2b12b4022291b84f54f5a8cb05bc345e6ed706130d7b2778c4d914d7"
ARCHIVE_BYTES = 1608994853


@dataclass(frozen=True)
class Package:
    root: Path
    candidate: Candidate
    base: dict
    public: str

    @property
    def module(self) -> Path:
        return self.root / PROFILE / "plugins/tao-browser"

    @property
    def installed(self) -> Path:
        return self.module / "versions" / SDK


def variant(original: Candidate, host: Path) -> dict:
    check_root(host, executable=True)
    require(set(host.iterdir()) == {host / HOST, host / "host.json"}, "unreviewed SDK build files")
    path = host / HOST
    manifest = host / "host.json"
    require(regular(manifest).st_size <= 1024**2 and stat.S_IMODE(regular(path).st_mode) == 0o500,
            "unexpected SDK artifacts")
    data = json.loads(manifest.read_bytes())
    require(canonical(data) == manifest.read_bytes() and data["sources"] == host_build.source_inputs()
            and data["image"] == inspect_image(path) and data["archives"].keys() == set(host_build.CRATES)
            and file_record(path) == {k: data[k] for k in ("bytes", "sha256")},
            "different host, compiler output or source")
    require(index_hash(original.record) == REVIEWED and data["sha256"] != original.files[HOST]["sha256"],
            "unexpected SDK source package")
    # Keep the original toolchain record exclusively for the client.
    result = {**original.record, "sourceInventory": REVIEWED, "sdkHost": data,
              "commands": {k: v for k, v in original.record["commands"].items() if k != HOST},
              "files": {**original.files, HOST: file_record(path)},
              "images": {**original.record["images"], HOST: data["image"]}}
    check_graphics(result["images"])
    return result


@contextmanager
def staged(original: Candidate, host: Path, record: dict, root: Path):
    with tempfile.TemporaryDirectory(dir=root, prefix="candidate-") as stage:
        candidate = Candidate(Path(stage), record)
        candidate.runtime.mkdir(mode=0o700)
        for name in candidate.files:
            source = (host if name == HOST else original.runtime) / name
            dest = candidate.runtime / name
            dest.parent.mkdir(mode=0o700, exist_ok=True, parents=True)
            shutil.copyfile(source, dest, follow_symlinks=False)
            dest.chmod(stat.S_IMODE(regular(source).st_mode))
        verify_tree(candidate.runtime, candidate.files)
        require(inspect_runtime(candidate.runtime) == record["images"], "changed runtime objects")
        yield candidate


@contextmanager
def signed(cache: Path, host: Path):
    original = reviewed_candidate(cache)
    record = variant(original, host)
    require(index_hash(record) == INVENTORY, "review both SDK builds before signing")
    with private_directory(sum(item["bytes"] for item in record["files"].values())) as root:
        signer = Signer()
        with staged(original, host, record, root) as candidate:
            receipt = _archive(candidate, root, signer, SDK)
            require(receipt["sha256"] == ARCHIVE and receipt["bytes"] == ARCHIVE_BYTES,
                    "unreviewed SDK package")
        # Discard the packaging input before materialization. No executable
        # may be used from either build directory during the desktop run.
        public = signer.public
        del signer
        yield Package(root, candidate, receipt, public)


def install(package: Package, output: Path, action: str, runner: Installer) -> dict:
    case, marker = {
        "install": ("install_sdk_candidate", "ACTIVATED " + ARCHIVE),
        "remove": ("uninstall_sdk_candidate", "REMOVED " + SDK),
    }[action]
    check_root(package.root, executable=True)
    require(package.base["version"] == SDK and package.base["sha256"] == ARCHIVE
            and index_hash(package.candidate.record) == INVENTORY, "unapproved SDK candidate")
    env = {**os.environ, "TAOMNI_CEF_QA_RUN": package.root.name.removeprefix(PREFIX),
           "TAOMNI_CEF_QA_PUBLIC": package.public, "TAOMNI_CEF_QA_INVENTORY": INVENTORY,
           "TAOMNI_CEF_QA_SDK_SHA256": ARCHIVE}
    log = output / (action + ".log")
    start = time.monotonic()
    with log.open("xb") as stream:
        result = runner.execute(case, root=ROOT / "src-tauri", env=env, stream=stream)
    lines = log.read_text(encoding="utf8").splitlines()
    require(result.returncode == 0 and sum("1 passed; 0 failed" in line for line in lines) == 1
            and sum("TAOMNI_CEF_QA_" in line for line in lines) == 1
            and sum(line.endswith("TAOMNI_CEF_QA_" + marker) for line in lines) == 1,
            "missing SDK installer confirmation")
    return {"action": action, "elapsed": time.monotonic() - start, "logSha256": digest(log)}


def check_install(package: Package) -> str:
    path = package.module / "active.json"
    require(regular(path).st_size < 1024**2, "oversized SDK activation")
    pointer = json.loads(path.read_bytes())
    require(pointer.get("activeVersion") == SDK and pointer.get("previousVersion") is None
            and package.base["version"] == SDK and package.base["sha256"] == ARCHIVE
            and index_hash(package.candidate.record) == INVENTORY, "invalid SDK activation")
    check_version(package.module, package.candidate, package.base)
    return digest(path)


@contextmanager
def materialized(package: Package):
    pointer = check_install(package)
    parent = runtime_tree.runtime_parent(package)
    target = parent / ("linux-" + ARCHIVE[:20])
    with tempfile.TemporaryDirectory(dir=parent, prefix=".incoming-") as tmp:
        stage = Path(tmp)
        runtime_tree.stage_payload(package.installed, package.candidate, stage)
        runtime_tree.check_files(stage, package.candidate)
        runtime_tree.publish_active(package, pointer, stage, target)
    runtime_tree.check_files(target, package.candidate)
    yield target, pointer
    runtime_tree.check_files(target, package.candidate)
    require(check_install(package) == pointer, "SDK activation changed")
    # Leave the verified runtime for the actual Core uninstaller.
