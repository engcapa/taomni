"""Ephemeral ED signatures and the real test-only Linux installer handoff."""
from __future__ import annotations

import base64
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import stat
import time
import zipfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from build_candidate import Candidate, validate
from distribution import canonical, digest, index_hash, regular, require, verify_tree
from installer_binary import Installer
from mapped_system import GRAPHICS as OBSERVED_GRAPHICS
from runtime_image import EXECUTABLES, HOST, check_root, inspect_runtime


ROOT = Path(__file__).resolve().parents[4]
REVIEWED = "89761770e67b21434dab4083ace1c2303416355bb432470ec93dfa1e1ef3ff13"
PREVIOUS = "9fa8e5e97375553df83adfd17d22faf9aeaa9831bc941cfc682ef828c74138ac"
PROFILE = "com.taomni.app.qa"
MODULE = "taomni-plugin-tao-browser"
PLATFORM = "linux-x86_64"
VERSION = "0.0.1-qa.1"
NEXT = "0.0.2-qa.1"
SDK = "0.0.3-qa.1"
WINDOWLESS = "0.0.4-qa.1"
CPU_VIEW = "0.0.5-qa.1"
HOSTED = (SDK, WINDOWLESS, CPU_VIEW)
ALL_VERSIONS = (VERSION, NEXT, *HOSTED)
PREFIX = "taomni-cef-qa-"


def manifest(version: str) -> dict:
    require(version in ALL_VERSIONS, "not a QA version")
    return {
        "id": MODULE, "slug": "tao-browser", "version": version, "name": "Taomni CEF QA only",
        "coreApiVersion": "1", "status": "provisional", "kind": "remote-client",
        "dataDir": "plugins/tao-browser", "platforms": [PLATFORM],
        "entry": {"host": "runtime/" + HOST, "protocol": 1},
        "tabs": [], "commands": ["cefqa/open", "cefqa/close"] if version in HOSTED else [],
        "permissions": [], "backupPaths": [],
        "legacyTables": [], "vaultFixedKeys": [], "snapshot": "file",
    }


def encode(value: bytes) -> str:
    return base64.b64encode(value).decode("ascii")


class Signer:
    """Disposable key. No trust store modification or on-disk secret material."""

    def __init__(self):
        self._key = Ed25519PrivateKey.generate()
        self._identifier = secrets.token_bytes(8)
        public = self._key.public_key().public_bytes_raw()
        packet = encode(b"Ed" + self._identifier + public)
        self.public = encode(f"untrusted comment: disposable QA key\n{packet}\n".encode("ascii"))

    def envelope(self, archive: Path, version: str, sha256: str) -> bytes:
        require(version in ALL_VERSIONS and len(sha256) == 64, "incorrect QA metadata")
        comment = (f"id={MODULE} version={version} platform={PLATFORM} "
                   f"coreApiVersion=1 sha256={sha256}").encode("ascii")
        with archive.open("rb") as src:
            prehash = hashlib.file_digest(src, "blake2b").digest()
        signature = self._key.sign(prehash)
        outer = self._key.sign(signature + comment)
        self._key.public_key().verify(signature, prehash)
        self._key.public_key().verify(outer, signature + comment)
        payload = encode(b"ED" + self._identifier + signature)
        return (f"untrusted comment: local QA only\n{payload}\n"
                f"trusted comment: {comment.decode()}\n{encode(outer)}\n").encode("ascii")


def check_observer_graphics(graphics: dict):
    # Bind the observer to a complete ABI pair, never a mix of two
    # distributions, a SONAME-only check or an ambient library search.
    require(set(graphics) == {"libEGL.so.1", "libGL.so.1"}
            and all(row["target"].startswith(name + ".") for name, row in graphics.items())
            and {row["target"]: (row["bytes"], row["sha256"])
                 for row in graphics.values()} == OBSERVED_GRAPHICS,
            "graphics observer differs from signed candidate")


def reviewed_candidate(cache: Path) -> Candidate:
    root = cache.absolute() / ("candidate-" + REVIEWED[:20])
    inventory = root / "qa-inventory.json"
    require(regular(inventory).st_size <= 1024**2 and digest(inventory) == REVIEWED,
            "build and review the pinned candidate before signing")
    result = Candidate(root, json.loads(inventory.read_bytes()))
    require(index_hash(result.record) == REVIEWED, "non-canonical inventory")
    validate(result)
    check_observer_graphics(result.record["graphics"])
    return result


def zip_entry(name: str, executable: bool = False) -> zipfile.ZipInfo:
    # Stored entries bound CPU during repeated negative controls. The measured
    # footprint is for this QA archive only, never a release download estimate.
    entry = zipfile.ZipInfo(name, (2026, 12, 3, 0, 0, 0))
    entry.create_system = 3
    entry.external_attr = (stat.S_IFREG | (0o700 if executable else 0o600)) << 16
    return entry


def check_zip(path: Path, hashes: dict, checksums: bytes) -> None:
    with zipfile.ZipFile(path) as package:
        names = package.namelist()
        require(len(names) == len(hashes) + 1 and set(names) == set(hashes) | {"SHA256SUMS"},
                "unexpected ZIP contents")
        require(package.read("SHA256SUMS") == checksums, "checksum list changed")
        for name, expected in hashes.items():
            with package.open(name) as src:
                require(hashlib.file_digest(src, "sha256").hexdigest() == expected,
                        "archive differs from the reviewed payload")


def write_archive(candidate: Candidate, root: Path, signer: Signer, version: str) -> dict:
    require(version in (VERSION, NEXT) and index_hash(candidate.record) == REVIEWED,
            "not the reviewed Linux QA build")
    return _archive(candidate, root, signer, version)


def archive_predecessor(candidate: Candidate, root: Path, signer: Signer) -> dict:
    # Historical input for installation only. It is never an executable candidate.
    require(index_hash(candidate.record) == PREVIOUS, "unrecognized predecessor")
    return _archive(candidate, root, signer, VERSION)


def unsigned_archive(candidate: Candidate, root: Path, version: str) -> Path:
    """Serialize and independently read the exact bytes before signing."""
    metadata = {"module.json": canonical(manifest(version)), "qa-inventory.json": canonical(candidate.record)}
    hashes = {"runtime/" + name: item["sha256"] for name, item in candidate.files.items()}
    hashes.update({name: hashlib.sha256(data).hexdigest() for name, data in metadata.items()})
    metadata["SHA256SUMS"] = "".join(f"{hashes[name]}  {name}\n" for name in sorted(hashes)).encode()
    stem = {VERSION: "test", NEXT: "next", SDK: "sdk", WINDOWLESS: "windowless", CPU_VIEW: "cpu-view"}[version]
    archive = root / f"{stem}.taomni-plugin"
    with zipfile.ZipFile(archive, "x") as package:
        for name, data in metadata.items():
            package.writestr(zip_entry(name), data)
        for name in sorted(candidate.files):
            info = zip_entry("runtime/" + name, name in EXECUTABLES)
            with (candidate.runtime / name).open("rb") as src, package.open(info, "w") as target:
                shutil.copyfileobj(src, target, length=1024**2)
    check_zip(archive, hashes, metadata["SHA256SUMS"])
    return archive


def _archive(candidate: Candidate, root: Path, signer: Signer, version: str) -> dict:
    archive = unsigned_archive(candidate, root, version)
    stem = archive.stem
    sha = digest(archive)
    detached = signer.envelope(archive, version, sha)
    with (root / f"{stem}.minisig").open("xb") as out:
        out.write(detached)
    return {"sha256": sha, "version": version, "bytes": regular(archive).st_size,
            "envelopeSha256": hashlib.sha256(detached).hexdigest()}


@dataclass(frozen=True)
class Package:
    root: Path
    candidate: Candidate
    public: str
    base: dict
    update: dict

    @property
    def module(self) -> Path:
        return self.root / PROFILE / "plugins/tao-browser"

    @property
    def installed(self) -> Path:
        return self.module / "versions" / VERSION


@contextmanager
def private_directory(size: int):
    root = Path("/tmp") / (PREFIX + secrets.token_hex(16))
    root.mkdir(mode=0o700)
    original = root.stat()
    try:
        check_root(root, executable=True, needed=size * 12 + 1024**3)
        yield root
    finally:
        require(shutil.rmtree.avoids_symlink_attacks and root.resolve() == root
                and os.path.samestat(original, root.lstat()), "refuse redirected cleanup")
        shutil.rmtree(root)
        require(not os.path.lexists(root), "QA root still present")


@contextmanager
def signed_run(cache: Path):
    candidate = reviewed_candidate(cache)
    size = sum(item["bytes"] for item in candidate.files.values())
    with private_directory(size) as root:
        signer = Signer()
        base = write_archive(candidate, root, signer, VERSION)
        update = write_archive(candidate, root, signer, NEXT)
        public = signer.public
        del signer
        yield Package(root, candidate, public, base, update)


def installer(package: Package, output: Path, action: str, runner: Installer) -> dict:
    case, required = {
        "install": ("install_signed_candidate", "ACTIVATED " + package.base["sha256"]),
        "update": ("verify_signed_update", "ROLLED_BACK " + package.update["sha256"]),
        "replace": ("replacement::activate_replacement", "REPLACED " + package.update["sha256"]),
        "restore": ("replacement::rollback_replacement", "RESTORED " + PREVIOUS),
        "remove": ("uninstall_signed_candidate", "REMOVED " + VERSION),
    }[action]
    inventory = index_hash(package.candidate.record)
    require(inventory in (PREVIOUS, REVIEWED), "untrusted QA inventory")
    if action in ("replace", "restore"):
        require(inventory == PREVIOUS, "expected previous QA installation")
    if action == "update":
        require(inventory == REVIEWED, "expected same-payload update")
    check_root(package.root, executable=True)
    log = output / (action + ".log")
    env = {**os.environ, "TAOMNI_CEF_QA_RUN": package.root.name.removeprefix(PREFIX),
           "TAOMNI_CEF_QA_PUBLIC": package.public, "TAOMNI_CEF_QA_INVENTORY": inventory if action == "install" else REVIEWED,
           "TAOMNI_CEF_QA_SHA256": package.base["sha256"],
           "TAOMNI_CEF_QA_NEXT_SHA256": package.update["sha256"]}
    started = time.monotonic()
    with log.open("xb") as out:
        result = runner.execute(case, root=ROOT / "src-tauri", env=env, stream=out)
    text = log.read_text(encoding="utf-8", errors="replace")
    require(result.returncode == 0 and "1 passed; 0 failed" in text
            and text.count("TAOMNI_CEF_QA_" + required) == 1, f"failed real installer: {action}")
    evidence = {"action": action, "elapsed": time.monotonic() - started,
                "logSha256": digest(log),
                "archive": (package.update if action == "replace" else package.base)["sha256"]}
    if action == "update":
        failures = ["missing", "changed", "link"]
        require(all(text.count("TAOMNI_CEF_QA_REFUSED " + kind) == 1 for kind in failures),
                "missing real installer rejection")
        evidence.update(rejected=failures, rolledBack=package.update["sha256"])
    return evidence


def check_install(package: Package, *, updated: bool) -> str:
    pointer = package.module / "active.json"
    require(regular(pointer).st_size < 1024**2, "oversized active pointer")
    active = json.loads(pointer.read_bytes())
    require(active.get("activeVersion") == VERSION
            and active.get("previousVersion") == (NEXT if updated else None), "wrong version")
    require(package.base["version"] == VERSION, "wrong base version")
    check_version(package.module, package.candidate, package.base)
    return digest(pointer)


def check_version(module: Path, candidate: Candidate, receipt: dict) -> None:
    version = receipt["version"]
    require(version in ALL_VERSIONS, "unexpected installed version")
    root = module / "versions" / version
    require(root.resolve() == root, "redirected installed version")
    for name, value in (("module.json", manifest(version)), ("qa-inventory.json", candidate.record)):
        path = root / name
        expected = canonical(value)
        require(regular(path).st_size == len(expected) and path.read_bytes() == expected,
                "installed metadata changed")
    proof = root / ".taomni-trust"
    archive = proof / "package.taomni-plugin"
    signature = proof / "signature.minisig"
    require(proof.resolve() == proof and regular(archive).st_size == receipt["bytes"]
            and digest(archive) == receipt["sha256"]
            and regular(signature).st_size < 1024**2 and digest(signature) == receipt["envelopeSha256"],
            "installation proof changed")
    verify_tree(root / "runtime", candidate.files)
    require(inspect_runtime(root / "runtime") == candidate.record["images"], "wrong runtime")
