"""Separate SDK-only and SDK plus CEF OSR archives with disjoint pins.

Only the latter may also change the CEF client. Never use either in the
ordinary launch matrix. Each version has its own inventory and ZIP digest.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import re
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
from runtime_image import CLIENT, HOST, check_root, inspect_image, inspect_runtime
import runtime_tree
from signed_package import (CPU_VIEW, PREFIX, PROFILE, REVIEWED, ROOT, SDK, WINDOWLESS, Signer, _archive,
                            check_version, manifest, private_directory, reviewed_candidate)


@dataclass(frozen=True)
class Pin:
    version: str
    inventory: str
    archive: str
    size: int
    mode: str


DISPLAY = Pin(SDK,
              "41a94c696a405e89e5504ba2db9f62638dcf40789a9fff26d33db08730fc47ad",
              "77b345ae4386a6bd4a0c8e1115f8da022b98c06e8f3590c764dafa5923735371",
              1609002620, "display-blank")
OFFSCREEN = Pin(WINDOWLESS,
                "247dd2afc639dd226f34ceb24b11e76c6b285616db79edec990f8628cea8ad8e",
                "ec192b1a570b62214d3e6a0239b74fa76e6c697bd427e1cac7451dbef03ca8d6",
                1608996086, "windowless")
CPU = Pin(CPU_VIEW,
          "81a54dc336f7e899a7fb2974ab18d3c4881079e2eeecc3009cda685a2e5f1c8f",
          "42be0b6729dc05dede0fed07c44cd1b8e65bde9b559645d0a7c456112ff61f37",
          1608996166, "cpu-view")


def pinned(inventory: str) -> Pin:
    matches = [row for row in (DISPLAY, OFFSCREEN, CPU) if row.inventory == inventory]
    require(len(matches) == 1 and len(inventory) == 64 and len(matches[0].archive) == 64
            and matches[0].size > 0, "unreviewed SDK package")
    return matches[0]


def version(record: dict) -> str:
    producer = record["sdkHost"]
    offscreen = "windowless" in producer
    cpu = "qa_cpu_view" in producer["flags"]
    require(not cpu or offscreen, "CPU renderer missing OSR")
    return (CPU_VIEW if cpu else WINDOWLESS) if offscreen else SDK


@dataclass(frozen=True)
class Package:
    root: Path
    candidate: Candidate
    base: dict
    public: str
    rollback_until: int | None = None

    @property
    def pin(self) -> Pin:
        return pinned(index_hash(self.candidate.record))

    @property
    def module(self) -> Path:
        return self.root / PROFILE / "plugins/tao-browser"

    @property
    def installed(self) -> Path:
        return self.module / "versions" / self.pin.version


def activation(pin: Pin, until: int | None = None) -> dict:
    require(pinned(pin.inventory) == pin, "unreviewed activation")
    data = {"activeVersion": pin.version, "previousVersion": None}
    if until is not None:
        require(pin in (DISPLAY, CPU) and type(until) is int and 0 < until < 2**63,
                "unexpected SDK replacement")
        data.update(previousVersion=(CPU if pin == DISPLAY else DISPLAY).version, rollbackUntil=until)
    return data


def pointer(pin: Pin, until: int | None = None) -> str:
    return hashlib.sha256(json.dumps(activation(pin, until), indent=2).encode("ascii")).hexdigest()


def initial_pointer(pin: Pin) -> str:
    return pointer(pin)


def identity(pin: Pin, envelope: str, until: int | None = None) -> dict:
    require(pinned(pin.inventory) == pin and re.fullmatch("[a-f0-9]{64}", envelope),
            "unexpected signed SDK identity")
    info = dict(version=pin.version, archive=pin.archive, bytes=pin.size, envelope=envelope,
                inventory=pin.inventory, manifest=index_hash(manifest(pin.version)),
                pointer=pointer(pin, until))
    if until is not None:
        info.update(previous=activation(pin, until)["previousVersion"], until=until)
    return info


def binding(package: Package) -> bytes:
    pin = package.pin
    require(version(package.candidate.record) == pin.version and package.base["version"] == pin.version
            and package.base["sha256"] == pin.archive and package.base["bytes"] == pin.size
            and 68 <= len(package.public) <= 512 and re.fullmatch(r"[A-Za-z0-9+/]+={0,2}", package.public),
            "unbound SDK desktop")
    return canonical({**identity(pin, package.base["envelopeSha256"], package.rollback_until),
                      "public": package.public})


def variant(original: Candidate, host: Path) -> dict:
    check_root(host, executable=True)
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
    windowless = "windowless" in data
    cpu = version({"sdkHost": data}) == CPU_VIEW
    names = {host / HOST, manifest}
    if windowless:
        names.add(host / CLIENT)
    require(set(host.iterdir()) == names
            and data["flags"].count("qa_windowless") == int(windowless)
            and data["flags"].count("qa_cpu_view") == int(cpu), "unexpected SDK build files")
    changed = {HOST: file_record(path)}
    images = {HOST: data["image"]}
    commands = {k: v for k, v in original.record["commands"].items() if k != HOST}
    if windowless:
        import windowless_build
        entry = host / CLIENT
        proof = data["windowless"]
        require(stat.S_IMODE(regular(entry).st_mode) == 0o500
                and proof["sources"] == windowless_build.sources()
                and proof["image"] == inspect_image(entry)
                and proof["command"] == windowless_build.command(Path("$CACHE"), Path("$STAGE"), cpu_view=cpu)
                and file_record(entry) == {k: proof[k] for k in ("bytes", "sha256")}
                and proof["sha256"] != original.files[CLIENT]["sha256"], "wrong windowless image")
        changed[CLIENT] = file_record(entry)
        commands[CLIENT] = proof["command"]
        images[CLIENT] = proof["image"]
    result = {**original.record, "sourceInventory": REVIEWED, "sdkHost": data,
              "commands": commands, "files": {**original.files, **changed},
              "images": {**original.record["images"], **images}}
    check_graphics(result["images"])
    return result


@contextmanager
def staged(original: Candidate, host: Path, record: dict, root: Path):
    with tempfile.TemporaryDirectory(dir=root, prefix="candidate-") as stage:
        candidate = Candidate(Path(stage), record)
        candidate.runtime.mkdir(mode=0o700)
        for name in candidate.files:
            source = (host if candidate.files[name] != original.files[name] else original.runtime) / name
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
    pin = pinned(index_hash(record))
    require(version(record) == pin.version, "wrong SDK variant")
    with private_directory(sum(item["bytes"] for item in record["files"].values())) as root:
        signer = Signer()
        with staged(original, host, record, root) as candidate:
            receipt = _archive(candidate, root, signer, pin.version)
            require(receipt["sha256"] == pin.archive and receipt["bytes"] == pin.size,
                    "unreviewed SDK package")
        # Discard the packaging input before materialization. No executable
        # may be used from either build directory during the desktop run.
        public = signer.public
        del signer
        yield Package(root, candidate, receipt, public)


def install(package: Package, output: Path, action: str, runner: Installer) -> dict:
    pin = package.pin
    case, marker = {
        "install": ("install_sdk_candidate", "ACTIVATED " + pin.archive),
        "remove": ("uninstall_sdk_candidate", "REMOVED " + pin.version),
        "upgrade": ("replacement::activate_sdk_upgrade", "REPLACED " + CPU.archive),
        "rollback": ("replacement::rollback_sdk_upgrade", "RESTORED " + DISPLAY.inventory),
    }[action]
    check_root(package.root, executable=True)
    require(package.base["version"] == pin.version and package.base["sha256"] == pin.archive
            and version(package.candidate.record) == pin.version, "unapproved SDK candidate")
    env = {**os.environ, "TAOMNI_CEF_QA_RUN": package.root.name.removeprefix(PREFIX),
           "TAOMNI_CEF_QA_PUBLIC": package.public, "TAOMNI_CEF_QA_INVENTORY": pin.inventory,
           "TAOMNI_CEF_QA_SDK_VERSION": pin.version, "TAOMNI_CEF_QA_SDK_SHA256": pin.archive}
    if action in ("upgrade", "rollback"):
        require(pin == CPU and package.rollback_until is None, "wrong SDK upgrade pair")
        env["TAOMNI_CEF_QA_SDK_PRIOR"] = DISPLAY.inventory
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
    pin = package.pin
    until = package.rollback_until
    if until is not None:
        require(type(until) is int and 0 < until - int(time.time()) <= 7 * 86400,
                "SDK rollback deadline invalid or expired")
    expected = pointer(pin, until)
    require(digest(path) == expected and json.loads(path.read_bytes()) == activation(pin, until)
            and package.base["version"] == pin.version and package.base["sha256"] == pin.archive
            and version(package.candidate.record) == pin.version, "invalid SDK activation")
    check_version(package.module, package.candidate, package.base)
    require(digest(path) == expected, "SDK pointer changed")
    return expected


@contextmanager
def materialized(package: Package):
    pointer = check_install(package)
    parent = runtime_tree.runtime_parent(package)
    target = parent / ("linux-" + package.pin.archive[:20])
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
