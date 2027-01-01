"""Offline evidence checks for the Windows CEF installation matrices.

Checks use archived metadata and an optional caller-supplied package prehash.
No installer, trust configuration, live process or private key is needed.
"""
from __future__ import annotations

from base64 import b64decode
import json
import re

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from candidate import EXE, HOST, NEEDED, QA_IMAGES, VENDOR, distribution, notices, relative, require
from installation_history import CONTROL_SOURCES
from receipt_archive import digest

BASE = "0.0.1-qa.1"
NEXT = "0.0.2-qa.1"
FIXTURE = "plugin::verify::cef_windows_qa::"
# Preserve the historical wire format independently of future QA installers.
UPDATE_MANIFEST = {
    "id": "taomni-plugin-tao-browser", "slug": "tao-browser", "version": NEXT,
    "name": "Taomni CEF QA only", "coreApiVersion": "1", "status": "provisional",
    "kind": "remote-client", "dataDir": "plugins/tao-browser", "platforms": ["windows-x86_64"],
    "entry": {"host": "runtime/" + EXE, "protocol": 1},
    "tabs": [], "commands": [], "permissions": [], "backupPaths": [],
    "legacyTables": [], "vaultFixedKeys": [], "snapshot": "file",
}


def positive(value) -> bool:
    return type(value) is int and value > 0


def check_build(build: dict, *, supervised: bool) -> int:
    require(build["platform"] == "windows-x86_64", "unexpected distribution")
    expected = notices(distribution(build))
    images = QA_IMAGES if supervised else QA_IMAGES - {HOST}
    signing = build["signing"]
    require(isinstance(signing["qaImages"], list) and set(signing["qaImages"]) == images
            and len(signing["qaImages"]) == len(images) and signing["microsoftImage"] == VENDOR
            and re.fullmatch("[0-9A-F]{64}", signing["certificateSha256"]), "invalid recorded image set")
    entries = {}
    for path, item in build["inventory"].items():
        name = relative(path, "runtime/")
        require(positive(item["bytes"]) and item["bytes"] <= 512 * 1024**2
                and digest(item["sha256"]), "invalid file metadata")
        entries[name] = item
    require(len({key.casefold() for key in entries}) == len(entries), "duplicate runtime file")
    require({name for name in entries if name.lower().endswith((".exe", ".dll"))} == images | {VENDOR}
            and NEEDED | {"v8_context_snapshot.bin", "vk_swiftshader_icd.json"} <= entries.keys()
            and all(entries[name]["sha256"] == value for name, value in expected.items()),
            "incomplete runtime inventory")
    return sum(item["bytes"] for item in entries.values())


def check_comment(encoded: str, archive: dict, version: str, *, prehash: bytes | None = None) -> None:
    """Verify the signed QA comment and, for a retained ZIP, its ED signature.

    Historical metadata without archive bytes only supports the outer check.
    Neither check establishes release trust.
    """
    require(digest(archive["sha256"]) and positive(archive["bytes"]), "invalid archive identity")
    public = b64decode(encoded, validate=True).split(b"\n")
    require(len(public) == 3 and public[0] == b"untrusted comment: disposable QA key" and not public[2],
            "unrecognized public key")
    key = b64decode(public[1], validate=True)
    lines = archive["sidecar"].encode("ascii").split(b"\n")
    expected = (f"id=taomni-plugin-tao-browser version={version} platform=windows-x86_64 "
                f"coreApiVersion=1 sha256={archive['sha256']}").encode("ascii")
    require(len(lines) == 5 and not lines[4] and lines[0] == b"untrusted comment: local QA only"
            and lines[2] == b"trusted comment: " + expected, "unexpected package metadata")
    packet = b64decode(lines[1], validate=True)
    outer = b64decode(lines[3], validate=True)
    require(len(key) == 42 and key[:2] == b"Ed" and len(packet) == 74 and packet[:2] == b"ED"
            and packet[2:10] == key[2:10] and len(outer) == 64, "mismatched QA metadata")
    try:
        verifier = Ed25519PublicKey.from_public_bytes(key[10:])
        verifier.verify(outer, packet[10:] + expected)
    except InvalidSignature:
        raise ValueError("unverified public comment") from None
    if prehash is not None:
        require(len(prehash) == 64, "invalid package prehash")
        try:
            verifier.verify(packet[10:], prehash)
        except InvalidSignature:
            raise ValueError("unverified retained package") from None


def logical_bytes(build: dict, runtime: int, clean: dict) -> int:
    """Mirror the immutable stage, retained proof and one materialized runtime."""
    def canonical_size(value: dict) -> int:
        return len((json.dumps(value, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8"))

    # SHA256SUMS has a 64-byte digest, two spaces and one LF for each member
    # except itself. The archived build is canonically encoded inside the ZIP.
    names = [*build["inventory"], "module.json", "qa-inventory.json"]
    checksums = sum(67 + len(name.encode("utf-8")) for name in names)
    proof = clean["bytes"] + len(clean["sidecar"].encode("ascii"))
    return 2 * runtime + proof + canonical_size(build) + canonical_size(UPDATE_MANIFEST) + checksums


def check_matrix_source(matrix: dict, kind: str, host: bool) -> dict:
    runner = matrix["runner"]
    needed = {"candidate.py", "package_qa.py", "runtime_tree.py", "fault_matrix.py"}
    if kind == "updates":
        needed.add("update_matrix.py")
        fixture = matrix["fixture"]
        require(fixture.keys() == {"cef_windows_qa.rs", "updates.rs"}
                and all(digest(value) for value in fixture.values()), "missing fixture evidence")
    require(needed <= runner.keys() and all(re.fullmatch(r"[a-z0-9_]+\.py", name) and digest(value)
                                         for name, value in runner.items()), "missing runner evidence")
    revision, reviewed = CONTROL_SOURCES[kind, host]
    for name, pin in reviewed.items():
        entries = runner if name.endswith(".py") else matrix["fixture"]
        require(entries.get(name) == pin, "incorrect historical control code")
    return {"referenceCommit": revision, "matchingFiles": sorted(reviewed)}


def check_faults(matrix: dict, base: str, runtime_bytes: int) -> None:
    require(re.fullmatch(re.escape(BASE + "-" + base[:16]) + "-[0-9a-f]{16}", matrix["previous"])
            and re.fullmatch("fault-[0-9a-f]{16}", matrix["failedTarget"]), "unexpected tree references")
    quota = matrix["injectedAvailableBytes"]
    require(positive(quota) and quota == runtime_bytes - 1, "unexpected materialization quota")


def check_updates(matrix: dict, build: dict, runtime_bytes: int, controls: dict) -> int:
    archives = matrix["archives"]
    require(archives.keys() == (controls.keys() - {"space"}) | {"clean"}, "unexpected update archive set")
    values = {archive["sha256"] for archive in archives.values()}
    require(len(values) == len(archives) and all(digest(value) for value in values)
            and matrix["baseArchiveSha256"] not in values, "reused update identity")
    required = logical_bytes(build, runtime_bytes, archives["clean"])
    require(positive(matrix["requiredBytes"]) and matrix["requiredBytes"] == required
            and positive(matrix["quotaBytes"]) and matrix["quotaBytes"] == required - 1,
            "unexpected signed update quota")
    return required


def check_control(matrix: dict, kind: str, name: str, reason: str) -> bool:
    row = matrix["controls"][name]
    if row["reason"] != reason:
        return False
    if kind == "faults":
        # Cross-check recorded assertions only. The previous directory and
        # active.json are gone, so this does not independently rehash either.
        return all(row[key] is True for key in ("previousIntact", "pointerIntact", "unpublished"))
    archive = matrix["archives"]["clean" if name == "space" else name]
    return digest(row["archiveSha256"]) and row["archiveSha256"] == archive["sha256"]


def fixture_markers(log: str, fixture: str) -> list[str]:
    """Require one exact Rust fixture and its ordered, unambiguous output."""
    lines = log.splitlines()
    prefix = "test " + FIXTURE + fixture + " ... "
    results = [row for row in lines if row.startswith("test result:")]
    require(len(results) == 1 and re.fullmatch(
        r"test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; [0-9]+ filtered out; finished in [0-9.]+s",
        results[0]), "missing exact Rust success")
    require([row for row in lines if row.startswith("running ")] == ["running 1 test"]
            and lines.count("ok") == 1, "ambiguous Rust result")
    begin, end = lines.index("running 1 test"), lines.index("ok")
    require(begin < end < lines.index(results[0]) and lines[begin + 1].startswith(prefix),
            "incomplete Rust fixture")
    evidence = [lines[begin + 1].removeprefix(prefix), *lines[begin + 2:end]]
    require(all(row.startswith("TAOMNI_CEF_QA_") for row in evidence)
            and sum(row.count("TAOMNI_CEF_QA_") for row in lines) == len(evidence),
            "unexpected fixture marker")
    return evidence


def update_markers(matrix: dict, controls: dict) -> list[str]:
    archives = matrix["archives"]
    lines = ["TAOMNI_CEF_QA_BASE " + BASE]
    for name, reason in controls.items():
        archive = archives["clean" if name == "space" else name]
        lines.append(f"TAOMNI_CEF_QA_REFUSED {name} {archive['sha256']} {reason}")
    return [*lines, f"TAOMNI_CEF_QA_BYTES {matrix['requiredBytes']} {matrix['quotaBytes']}",
            "TAOMNI_CEF_QA_ROLLED_BACK " + archives["clean"]["sha256"]]
