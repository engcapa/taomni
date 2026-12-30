"""One-change, real-size signed update fixtures for the isolated installer only."""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
from pathlib import Path
import stat
import zipfile

from build_candidate import Candidate
from distribution import canonical, digest, index_hash, regular, require
from runtime_image import CLIENT, EXECUTABLES, HOST
from signed_package import NEXT, REVIEWED, Signer, check_zip, manifest, zip_entry


@dataclass(frozen=True)
class Fault:
    target: str
    operation: str
    refusal: str


# This is a closed list. No input path, ZIP attribute or mutation comes from
# a CLI parameter, an untrusted manifest, or a receipt under review.
FAULTS = {
    "missing-host": Fault(HOST, "omit", "missing-entry"),
    "linked-client": Fault(CLIENT, "link", "archive-link"),
    "wrong-comment": Fault("", "comment", "outer-digest"),
    "missing-client": Fault(CLIENT, "omit", "missing-file"),
    "missing-notices": Fault("CREDITS.html", "omit", "missing-file"),
    "client-mode": Fault(CLIENT, "mode", "file-mode"),
    "client-machine": Fault(CLIENT, "machine", "image-architecture"),
    "cef-machine": Fault("libcef.so", "machine", "image-architecture"),
    "resource-content": Fault("resources.pak", "content", "file-content"),
    "inventory-change": Fault("", "inventory", "inventory-digest"),
}
LINK = b"../../outside-the-test-tree"


def payload(path: Path, operation: str):
    """Stream the shared library. Never load or execute a modified image."""
    if operation == "link":
        yield LINK
        return
    with path.open("rb") as stream:
        head = stream.read(1024**2)
        require(head, "missing fault input")
        if operation == "machine":
            require(head[:4] == b"\x7fELF" and head[18:20] == b"\x3e\0", "unexpected ELF")
            head = head[:18] + b"\xb7\0" + head[20:]
        elif operation == "content":
            head = bytes([head[0] ^ 1]) + head[1:]
        else:
            require(operation in ("copy", "mode"), "bad fault operation")
        yield head
        yield from iter(lambda: stream.read(1024**2), b"")


def metadata(candidate: Candidate, fault: Fault) -> tuple[dict, dict]:
    inventory = canonical(candidate.record)
    if fault.operation == "inventory":
        # The changed inventory still describes this tree and parses as JSON.
        # A signed whitespace change must not satisfy the pinned digest.
        inventory += b"\n"
    meta = {"module.json": canonical(manifest(NEXT)), "qa-inventory.json": inventory}
    hashes = {"runtime/" + name: item["sha256"] for name, item in candidate.files.items()}
    if fault.target:
        key = "runtime/" + fault.target
        require(key in hashes, "missing source of fault")
        if fault.operation == "omit":
            del hashes[key]
        elif fault.operation != "mode":
            stamp = hashlib.sha256()
            for block in payload(candidate.runtime / fault.target, fault.operation):
                stamp.update(block)
            require(stamp.hexdigest() != hashes[key], "unchanged test payload")
            hashes[key] = stamp.hexdigest()
    hashes.update({name: hashlib.sha256(data).hexdigest() for name, data in meta.items()})
    meta["SHA256SUMS"] = "".join(f"{hashes[name]}  {name}\n" for name in sorted(hashes)).encode()
    return meta, hashes


def write_payload(candidate: Candidate, archive: Path, fault: Fault) -> None:
    meta, hashes = metadata(candidate, fault)
    with zipfile.ZipFile(archive, "x") as package:
        for name, data in meta.items():
            package.writestr(zip_entry(name), data)
        for name in sorted(candidate.files):
            operation = fault.operation if name == fault.target else "copy"
            if operation == "omit":
                continue
            info = zip_entry("runtime/" + name, name in EXECUTABLES and operation != "mode")
            if operation == "link":
                info.external_attr = (stat.S_IFLNK | 0o700) << 16
            with package.open(info, "w") as target:
                for chunk in payload(candidate.runtime / name, operation):
                    target.write(chunk)
    check_zip(archive, hashes, meta["SHA256SUMS"])


def signed_fault(candidate: Candidate, root: Path, signer: Signer, case: str) -> dict:
    require(case in FAULTS and index_hash(candidate.record) == REVIEWED, "unreviewed fault source")
    fault = FAULTS[case]
    archive = root / "fault.taomni-plugin"
    write_payload(candidate, archive, fault)
    sha = digest(archive)
    comment = "0"*64 if fault.operation == "comment" else sha
    detached = signer.envelope(archive, NEXT, comment)
    with (root / "fault.minisig").open("xb") as output:
        output.write(detached)
    return dict(case=case, sha256=sha, comment=comment, bytes=regular(archive).st_size,
                envelopeSha256=hashlib.sha256(detached).hexdigest())
