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
    "missing-host": (1_607_134_341, "eb6c0f04e55ec7a9819b6787973f6a8f3243bda9aa4a68e83f01289b1394c777"),
    "linked-client": (1_607_063_373, "fe5064cbad50785406eca2b3ed9e7f98802d9a3bf036bde8b9b4e2d3e0dc3104"),
    "wrong-comment": (1_607_192_146, "6f242d140ec46fcc32b7dcdf9c5e67c72dc3615877b211c302e2488e4e63362a"),
    "missing-client": (1_607_063_140, "c4d00101657d5127996a3a2eb0a1f4f6f8b34b1741fac41e687a309498cc5d5a"),
    "missing-notices": (1_601_674_674, "25836ebdbaef3bf1699eda33f132855663dff9188283907b1ca86cfd6faeedeb"),
    "client-mode": (1_607_192_146, "3c0217f0c68ec5430ec0fcf2369e9227be9a60366283c097c973d1ab7f1aba61"),
    "client-machine": (1_607_192_146, "fd0fdcd2d79365b686dba7c8eddd664fce235cd47a301ca54d333330dfdf4864"),
    "cef-machine": (1_607_192_146, "c289d66254e8b4af22973db3426f5907cbd10fddba97b35f215e07130f85bab1"),
    "resource-content": (1_607_192_146, "af87593d0db44017ca5a4be880db5c785d842d7c5bd84ca60d33a697445f6403"),
    "inventory-change": (1_607_192_147, "f29452bf44a6732f23665732aa90a6eb68568c05aff77c1e2cca8383c80c9e1c"),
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
