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
    "missing-host": (1_607_084_810, "2711c79b30037672470b7f53b41706aabba0a208f762556c59e722d504201720"),
    "linked-client": (1_607_053_322, "d077c9b5ea8aab671b779da2d3f0fccd843a5ae0f5316f92346a8f3b0825ac88"),
    "wrong-comment": (1_607_133_687, "1057f773453515b56707dd0d0b64a1213bca0fb467cac235a1ae9badfec60de2"),
    "missing-client": (1_607_053_089, "ff8d19a1ad55cc729b4d58634e5c3a9c235bd19557fe9e636f406d5a4355f6b4"),
    "missing-notices": (1_601_616_215, "9797a9dcb42a5fd9ee028b522ffc131f05a29202cbff3850a2ff1449a5c511f8"),
    "client-mode": (1_607_133_687, "a26ff4237da3301daadeaca10c8dcdfda49ecabc8126a1c83780d60895b80b5f"),
    "client-machine": (1_607_133_687, "61fd26af263dc71326133c65a1bf147c0dbafee97dc49f04d352f956e480d4cd"),
    "cef-machine": (1_607_133_687, "c77b16a7dac2cee0af6010bcd6abd67d66edf1302065582d5b663a59f9e03e5c"),
    "resource-content": (1_607_133_687, "6332010ec48812c27b0e9fc97005c03d22073ea7a49303f570b3f333ca4ac2eb"),
    "inventory-change": (1_607_133_688, "4e2c4289e614f801406b2adaf2c549eee09f0b1674043acd9a139c44f9a414d7"),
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
