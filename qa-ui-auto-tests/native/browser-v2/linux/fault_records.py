"""Reconcile the full signed rejection matrix without executing anything in it."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re

from distribution import require
from fault_packages import FAULTS
from installer_binary import PREFIX
from receipt_replay import (
    ARCHIVE, BASE_SHA, NEXT_SHA, Archive, check_installer, check_log, parse,
)
from signed_package import NEXT, REVIEWED, VERSION


SCHEMA = "linux-cef-qa-signed-refusals-v1"
# Exact stored ZIPs produced from the reviewed Linux payload, before signing.
PINS = {
    "missing-host": (1_607_111_186, "f3c7bba44d2ec6a43ea87df8ab7d7c07d7b6d2cd2221d1baf7addc3cc382173d"),
    "linked-client": (1_607_053_754, "5ca84ff6b92506ea775b270c2f56a7652ae0028aed7a64fbe95bd908dbecd1ed"),
    "wrong-comment": (1_607_160_063, "09c6473b9a399653328e288071349a0054ce4eec21d9a57022387da1c9b26c76"),
    "missing-client": (1_607_053_521, "5a6b6f2c041bddb40d9b73089c251ff385480a9d457782f3dbf18b44d67d817a"),
    "missing-notices": (1_601_642_591, "c816f961cb665d65feb4d23bcc418569e7fcf181ec11b49e1a7b66af7430ce0e"),
    "client-mode": (1_607_160_063, "657b88ec1f572ccea2707b8b3e1584003e4d7c04540ce4d13256fcdc28d47d99"),
    "client-machine": (1_607_160_063, "b29121a3826c0950a4ff1b699c74993338930832f38a88189a5b8ec354d435ae"),
    "cef-machine": (1_607_160_063, "9fbc0360184323d904ecef322b6d944de0fb88ef9efb696a03f80c65ae6bb230"),
    "resource-content": (1_607_160_063, "5558dffc5ff54e4285a07c9944aacaca61a53c2e41a5f7ce16fc67d6e6d89046"),
    "inventory-change": (1_607_160_064, "16f7de8a724fa4f7a714e8b9fbbffe0785788d8ef49fea206bf9ed69481bab11"),
}


def valid(value):
    return isinstance(value, str) and re.fullmatch("[a-f0-9]{64}", value)


def check_bytes(case: str, receipt: dict):
    require(case in PINS and case in FAULTS and receipt["case"] == case,
            "unexpected signed update control")
    size, digest = PINS[case]
    require(type(receipt["bytes"]) is int and receipt["bytes"] == size
            and receipt["sha256"] == digest and valid(receipt["envelopeSha256"])
            and receipt["comment"] == ("0"*64 if case == "wrong-comment" else digest),
            "unexpected fault contents")


def check_denial(text: str, sha: str, reason: str):
    marker = f"UPDATE_DENIED {reason} {sha}"
    require(text.count("running 1 test") == 1 and text.count("test result:") == 1
            and "test result: ok. 1 passed; 0 failed; 0 ignored;" in text
            and text.count(PREFIX) == 1 and f"test {PREFIX}faults::reject_signed_update ... " in text
            and re.findall(r"TAOMNI_CEF_QA_([^\r\n]+)", text) == [marker]
            and text.count("TAOMNI_CEF_QA_") == 1, "incomplete signed refusal")


def verify_matrix(row: dict):
    require(row["schema"] == SCHEMA and row["inventory"] == REVIEWED
            and row["stage"] == "complete" and row["platform"] == "x86_64"
            and valid(row["qaPublicKeySha256"]) and row["launched"] is False
            and row["sandboxGatePassed"] is False and row["cleanup"] is True
            and row["retained"] is True, "incomplete or inapplicable refusal run")
    for name, version, digest in (("base", VERSION, BASE_SHA), ("update", NEXT, NEXT_SHA)):
        item = row[name]
        require(item["version"] == version and type(item["bytes"]) is int and item["bytes"] == ARCHIVE
                and item["sha256"] == digest and valid(item["envelopeSha256"]), "different package")
    first = row["initialPointer"]
    require(valid(first) and valid(row["restoredPointer"]) and first != row["restoredPointer"]
            and row["restoredRuntime"] == "linux-" + BASE_SHA[:20], "unconfirmed recovery")
    require(list(PINS) == list(FAULTS) == [entry["case"] for entry in row["denials"]],
            "missing or repeated signed refusal")
    signatures = {row["base"]["envelopeSha256"], row["update"]["envelopeSha256"]}
    for entry in row["denials"]:
        case = entry["case"]
        check_bytes(case, entry)
        require(entry["refusal"] == FAULTS[case].refusal and entry["pointer"] == first
                and entry["retained"] is True, "wrong refusal or lost active state")
        signatures.add(entry["envelopeSha256"])
    require(len(signatures) == len(FAULTS)+2, "reused package signature")
    update = row["updateResult"]
    require(update["rejected"] == ["missing", "changed", "link"] and update["rolledBack"] == NEXT_SHA,
            "retry or rollback missing")


def replay(directory: Path, expected: str) -> dict:
    archive = Archive(directory)
    report = parse(archive.read("receipt.json", expected))
    verify_matrix(report)
    check_installer(archive, report)
    for key, action in (("install", "install"), ("updateResult", "update"), ("remove", "remove")):
        item = report[key]
        require(item["action"] == action and item["archive"] == BASE_SHA, "wrong installer operation")
        text = archive.read(action + ".log", item["logSha256"]).decode("utf-8")
        check_log(text, action, BASE_SHA, NEXT_SHA)
    for row in report["denials"]:
        text = archive.read(row["case"] + ".log", row["logSha256"]).decode("utf-8")
        check_denial(text, row["sha256"], row["refusal"])
    archive.finish()
    return dict(receipt=expected, signedRefusals=len(FAULTS), retry=True, restored=True,
                retained=True, launched=False, sandboxGatePassed=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("sha256")
    options = parser.parse_args()
    print(json.dumps(replay(options.directory, options.sha256), sort_keys=True))
