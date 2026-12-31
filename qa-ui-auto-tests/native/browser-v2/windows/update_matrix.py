"""Exercise a full-size signed QA upgrade and recovery without executing CEF.

Every archive is independently signed for version 0.0.2-qa.1 with the
disposable module key that signed the installed control. The candidate's
Authenticode identity, inner inventory and original files are never modified.
"""
import argparse
import hashlib
import json
import re
from pathlib import Path
import secrets
import shutil
import stat
import sys
import tempfile
import zipfile

from candidate import (
    CLIENT, EXE, HOST, ROOT, WORK, authenticode, check_tree, file_digest, identity, require,
)
from fault_matrix import wrong_machine
from package_qa import (
    FIXTURE, MANIFEST, Package, QaSigner, canonical, installed, run_fixture,
    signed_envelope, verify_active,
)
from runtime_tree import copy_runtime, inventory, materialize

NEXT = "0.0.2-qa.1"
BOOTSTRAP = "runtime/" + EXE
SUPERVISOR = "runtime/" + HOST
DLL = "runtime/" + CLIENT
LINK = "runtime/locales/en-US.pak"
CONTROLS = {
    "missing": "entry-absent",
    "linked": "archive-link",
    "digest": "outer-digest",
    "client-bytes": "inner-digest",
    "missing-host": "host-absent",
    "bootstrap-arm64": "bootstrap-machine",
    "host-arm64": "host-machine",
    "client-arm64": "client-machine",
    "space": "insufficient-space",
}
ARCHIVES = [name for name in CONTROLS if name != "space"] + ["clean"]


def write_update(package: Package, signer: QaSigner, variant: str) -> dict:
    """Change one property at a time and keep the ZIP checksums consistent
    except for the explicit mismatch control. Never mutate the installed tree.
    """
    require(variant in ARCHIVES, "unknown upgrade variant")
    files = package.proof["inventory"]
    archive = package.root / (variant + ".taomni-plugin")
    hashes = {}
    with tempfile.TemporaryDirectory(dir=package.root, prefix="editing-") as work, \
            zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as output:
        def write(name: str, data: bytes):
            output.writestr(name, data)
            hashes[name] = hashlib.sha256(data).hexdigest()

        write("module.json", canonical({**MANIFEST, "version": NEXT}))
        write("qa-inventory.json", canonical(package.proof))
        for name, entry in sorted(files.items()):
            original = package.directory / name
            if ((name == BOOTSTRAP and variant == "missing")
                    or (name == SUPERVISOR and variant == "missing-host")):
                continue
            if name == LINK and variant == "linked":
                link = zipfile.ZipInfo(name)
                link.create_system = 3
                link.external_attr = (stat.S_IFLNK | 0o777) << 16
                data = b"../outside.pak"
                output.writestr(link, data)
                hashes[name] = hashlib.sha256(data).hexdigest()
                continue
            if ((variant == "bootstrap-arm64" and name == BOOTSTRAP)
                    or (variant == "host-arm64" and name == SUPERVISOR)
                    or (variant == "client-arm64" and name == DLL)):
                copy = Path(work) / original.name
                shutil.copyfile(original, copy)
                wrong_machine(copy)
                output.write(copy, name)
                hashes[name] = file_digest(copy)
                continue
            if name == DLL and variant in {"client-bytes", "digest"}:
                data = bytearray(original.read_bytes())
                data[-1] ^= 1
                write(name, bytes(data))
                if variant == "digest":
                    hashes[name] = entry["sha256"]
                continue
            output.write(original, name)
            hashes[name] = entry["sha256"]
        checksums = "".join(f"{hashes[name]}  {name}\n" for name in sorted(hashes))
        output.writestr("SHA256SUMS", checksums.encode("utf8"))

    metadata = identity(archive)
    public, signature = signed_envelope(archive, metadata["sha256"], signer=signer, version=NEXT)
    require(public == package.public, "update did not use the installation key")
    with (package.root / (variant + ".minisig")).open("xb") as sidecar:
        sidecar.write(signature)
    return {**metadata, "sidecar": signature.decode("ascii")}


def record_outcomes(log: str, archives: dict) -> dict:
    verdicts = {}
    for control, reason in CONTROLS.items():
        archive = "clean" if control == "space" else control
        digest = archives[archive]["sha256"]
        marker = f"TAOMNI_CEF_QA_REFUSED {control} {digest} {reason}"
        require(log.splitlines().count(marker) == 1, "missing rejection " + control)
        verdicts[control] = {"reason": reason, "archiveSha256": digest}
    require(log.splitlines().count("TAOMNI_CEF_QA_ROLLED_BACK " + archives["clean"]["sha256"]) == 1,
            "missing successful upgrade and rollback")
    return verdicts


def run(candidate: Path, expected: str) -> Path:
    require(sys.platform == "win32" and candidate.parent == WORK
            and candidate.name.startswith("candidate-"), "requires a local Windows QA candidate")
    output = candidate / ("updates-" + secrets.token_hex(8))
    output.mkdir()
    print("Output", output, flush=True)
    fixture = ROOT / "src-tauri/src/plugin/verify/cef_windows_qa"
    receipt = {"passed": False, "buildReceiptSha256": expected, "archives": {},
               "runner": {p.name: file_digest(p) for p in Path(__file__).parent.glob("*.py")},
               "fixture": {p.name: file_digest(p) for p in [
                   fixture.with_suffix(".rs"), fixture / "updates.rs"]}}
    try:
        signer = QaSigner()
        with installed(candidate, expected, output, signer=signer) as package:
            receipt["baseArchiveSha256"] = package.digest
            previous = materialize(package)
            entries = inventory(package)
            before = (package.directory.parents[1] / "active.json").read_bytes()
            require(shutil.disk_usage(package.root).free >= 8 * 1024**3,
                    "insufficient space for signed upgrade controls")
            for name in ARCHIVES:
                receipt["archives"][name] = write_update(package, signer, name)
                print("Signed", name, receipt["archives"][name]["sha256"], flush=True)
            del signer
            clean = receipt["archives"]["clean"]["sha256"]
            receipt["seconds"] = run_fixture(
                package, output, "updates", FIXTURE + "updates::verify_signed_upgrades",
                "TAOMNI_CEF_QA_ROLLED_BACK " + clean,
            )
            log = (output / "updates.log").read_text("utf8", errors="replace")
            receipt["controls"] = record_outcomes(log, receipt["archives"])
            sizes = re.findall(r"^TAOMNI_CEF_QA_BYTES ([0-9]+) ([0-9]+)$", log, re.MULTILINE)
            require(len(sizes) == 1, "missing logical byte budget")
            minimum, quota = map(int, sizes[0])
            require(minimum > 0 and quota == minimum - 1, "incorrect space boundary")
            receipt.update({"requiredBytes": minimum, "quotaBytes": quota})
            require((package.directory.parents[1] / "active.json").read_bytes() == before,
                    "original active pointer not restored")
            # Verify the staged update remains independently usable after
            # rollback without executing either candidate or changing trust.
            update = package.directory.parent / NEXT
            proof = update / ".taomni-trust"
            require(file_digest(proof / "package.taomni-plugin") == clean
                    and (proof / "signature.minisig").read_bytes() ==
                    (package.root / "clean.minisig").read_bytes(), "update proof changed")
            name = NEXT + "-" + clean[:16] + "-" + secrets.token_hex(8)
            recovered = copy_runtime(update / "runtime", previous.parent, name, entries)
            signed = package.proof["signing"]
            require(authenticode(recovered, signed["certificateSha256"]) == signed,
                    "update image identity changed")
            check_tree(recovered, entries)
            check_tree(previous, entries)
            verify_active(package)
            receipt["recovered"] = True
        receipt["passed"] = True
    finally:
        (output / "updates.json").write_text(json.dumps(receipt, indent=2, sort_keys=True), "utf8")
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    args = parser.parse_args()
    run(args.candidate.resolve(strict=True), args.receipt_sha256)
