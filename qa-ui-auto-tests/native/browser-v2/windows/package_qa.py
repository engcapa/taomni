"""Exercise the real Core installer with an independent in-memory QA identity."""
from __future__ import annotations

import argparse
import base64
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import time
import zipfile
from collections.abc import Callable

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from candidate import (
    EXE, ROOT, authenticode, check_bootstrap, check_rejections, check_tree,
    file_digest, identity, read_candidate, require,
)

SLUG = "tao-browser"
MODULE = "taomni-plugin-" + SLUG
VERSION = "0.0.1-qa.1"
PLATFORM = "windows-x86_64"
PROFILE = "com.taomni.app.qa"
FIXTURE = "plugin::verify::cef_windows_qa::"
MANIFEST = {
    "id": MODULE, "slug": SLUG, "version": VERSION, "name": "Taomni CEF QA only",
    "coreApiVersion": "1", "status": "provisional", "kind": "remote-client",
    "dataDir": "plugins/" + SLUG, "platforms": [PLATFORM],
    "entry": {"host": "runtime/" + EXE, "protocol": 1},
    "tabs": [], "commands": [], "permissions": [], "backupPaths": [],
    "legacyTables": [], "vaultFixedKeys": [], "snapshot": "file",
}


@dataclass(frozen=True)
class Package:
    root: Path
    public: str
    digest: str
    proof: dict

    @property
    def directory(self) -> Path:
        return self.root / PROFILE / "plugins" / SLUG / "versions" / VERSION


def encode(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def signed_envelope(archive: Path, digest: str) -> tuple[str, bytes]:
    """Use the Minisign ED streaming envelope required for packages over 32 MiB."""
    key = Ed25519PrivateKey.generate()
    key_id = secrets.token_bytes(8)
    public = key.public_key()
    encoded = encode(b"Ed" + key_id + public.public_bytes_raw())
    comment = (f"id={MODULE} version={VERSION} platform={PLATFORM} "
               f"coreApiVersion=1 sha256={digest}").encode("ascii")
    with archive.open("rb") as stream:
        prehash = hashlib.file_digest(stream, "blake2b").digest()
    signature = key.sign(prehash)
    outer = key.sign(signature + comment)
    public.verify(signature, prehash)
    public.verify(outer, signature + comment)
    packet = encode(b"ED" + key_id + signature)
    detached = (f"untrusted comment: local QA only\n{packet}\n"
                f"trusted comment: {comment.decode()}\n{encode(outer)}\n")
    return encode(f"untrusted comment: disposable QA key\n{encoded}\n".encode()), detached.encode()


def canonical(data: dict) -> bytes:
    return (json.dumps(data, separators=(",", ":"), sort_keys=True) + "\n").encode("utf8")


def make_package(candidate: Path, record: dict, root: Path) -> Package:
    payload = candidate / "payload"
    files = record["inventory"]
    check_tree(payload, files)
    metadata = {"module.json": canonical(MANIFEST), "qa-inventory.json": canonical(record)}
    hashes = {name: value["sha256"] for name, value in files.items()}
    hashes.update({name: hashlib.sha256(data).hexdigest() for name, data in metadata.items()})
    metadata["SHA256SUMS"] = "".join(f"{hashes[name]}  {name}\n"
                                       for name in sorted(hashes)).encode()
    archive = root / "test.taomni-plugin"
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for name, data in metadata.items():
            output.writestr(name, data)
        for name in sorted(files):
            output.write(payload / name, name)
    # Verify the bytes actually in the archive before signing a stream from it.
    with zipfile.ZipFile(archive) as written:
        require(len(written.namelist()) == len(files) + len(metadata), "invalid package size")
        for name, expected in hashes.items():
            with written.open(name) as entry:
                require(hashlib.file_digest(entry, "sha256").hexdigest() == expected,
                        "package member changed")
        require(written.read("SHA256SUMS") == metadata["SHA256SUMS"], "checksum list changed")
    digest = file_digest(archive)
    public, detached = signed_envelope(archive, digest)
    with (root / "test.minisig").open("xb") as sidecar:
        sidecar.write(detached)
    return Package(root, public, digest, record)


def installer(package: Package, output: Path, *, remove: bool = False) -> float:
    action = "uninstall" if remove else "install"
    marker = ("TAOMNI_CEF_QA_REMOVED " + VERSION if remove
              else "TAOMNI_CEF_QA_ACTIVATED " + package.digest)
    name = FIXTURE + action + "_signed_candidate"
    env = {**os.environ, "TAOMNI_CEF_QA_RUN": package.root.name.removeprefix("TaomniCefQA-"),
           "TAOMNI_CEF_QA_SHA256": package.digest, "TAOMNI_CEF_QA_PUBLIC": package.public}
    started = time.monotonic()
    log = output / (action + ".log")
    with log.open("xb") as logs:
        result = subprocess.run(
            ["cargo", "test", "--lib", "--locked", "--offline", "--", "--ignored",
             "--exact", name, "--nocapture", "--test-threads=1"],
            cwd=ROOT / "src-tauri", env=env, stdout=logs, stderr=subprocess.STDOUT, timeout=1800,
        )
    text = log.read_text("utf-8", errors="replace")
    require(result.returncode == 0 and marker in text and "1 passed; 0 failed" in text,
            "Core " + action + " fixture failed; see " + str(log))
    return round(time.monotonic() - started, 3)


def verify_active(package: Package) -> None:
    directory = package.directory
    require(directory.resolve() == directory and package.root.resolve() == package.root,
            "installed path traverses a link")
    active = json.loads((directory.parents[1] / "active.json").read_bytes())
    require(active["activeVersion"] == VERSION and active["previousVersion"] is None,
            "wrong active version")
    require((directory / "module.json").read_bytes() == canonical(MANIFEST)
            and (directory / "qa-inventory.json").read_bytes() == canonical(package.proof),
            "installed QA identity changed")
    proof = directory / ".taomni-trust"
    require(file_digest(proof / "package.taomni-plugin") == package.digest
            and (proof / "signature.minisig").read_bytes() == (package.root / "test.minisig").read_bytes(),
            "stored proof changed")
    check_tree(directory / "runtime", {name.removeprefix("runtime/"): entry
                                       for name, entry in package.proof["inventory"].items()})
    check_bootstrap(directory / "runtime" / EXE)
    signing = package.proof["signing"]
    require(authenticode(directory / "runtime", signing["certificateSha256"]) == signing,
            "installed image signatures differ from the signed manifest")


@contextmanager
def guarded_cleanup(label: str, action: Callable[[], None]):
    """Keep the original failure alongside any independent cleanup failure."""
    try:
        yield
    except BaseException as primary:
        try:
            action()
        except BaseException as secondary:
            raise BaseExceptionGroup(label, [primary, secondary]) from None
        raise
    else:
        action()


@contextmanager
def disposable_root():
    base = Path(os.environ["LOCALAPPDATA"]) / "Temp"
    require(base.is_dir() and base.resolve() == base and not base.is_relative_to(ROOT),
            "use an independent ordinary local temp directory")
    require(shutil.disk_usage(base).free >= 4 * 1024**3, "insufficient installation space")
    nonce = secrets.token_hex(16)
    root = base / ("TaomniCefQA-" + nonce)
    root.mkdir()

    def remove():
        require(root.resolve() == root and root.parent == base and root.name == "TaomniCefQA-" + nonce,
                "refusing to clean a redirected QA directory")
        shutil.rmtree(root)

    with guarded_cleanup("QA cleanup failed", remove):
        yield root


@contextmanager
def installed(candidate: Path, expected: str, output: Path):
    record = read_candidate(candidate, expected)
    receipt = {"candidate": expected, "platform": PLATFORM, "qaOnly": True,
               "negativeControls": check_rejections(candidate, record)}
    report = output / "package.json"
    root = None
    try:
        with disposable_root() as root:
            package = make_package(candidate, record, root)
            receipt["archive"] = identity(root / "test.taomni-plugin")
            receipt["signingPublicKey"] = package.public
            receipt["sidecar"] = (root / "test.minisig").read_text("utf-8")
            print("Signed QA archive", receipt["archive"], flush=True)
            receipt["installTestSeconds"] = installer(package, output)

            def uninstall():
                receipt["removed"] = False
                receipt["uninstallTestSeconds"] = installer(package, output, remove=True)
                require(not package.directory.parent.exists(), "installed versions survived uninstall")
                require(not (package.directory.parents[1] / "runtime").exists(),
                        "materialized code survived uninstall")
                receipt["removed"] = True

            with guarded_cleanup("QA probe and uninstall failed", uninstall):
                verify_active(package)
                receipt["reopened"] = True
                print("Installed and checked the active version", flush=True)
                yield package
    finally:
        if root is not None:
            receipt["cleaned"] = not os.path.lexists(root)
        report.write_text(json.dumps(receipt, indent=2, sort_keys=True), "utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    args = parser.parse_args()
    source = args.candidate.resolve(strict=True)
    destination = source / ("install-" + secrets.token_hex(8))
    destination.mkdir()
    print("Output", destination, flush=True)
    with installed(source, args.receipt_sha256, destination):
        pass
