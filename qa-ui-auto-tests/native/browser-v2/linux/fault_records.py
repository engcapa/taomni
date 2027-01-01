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
    "missing-host": (1_607_368_551, "980a19d6bd26c5500e94bcb7a30fe15b85758499a3e71c788a4907db95058f5b"),
    "linked-client": (1_607_293_991, "de1a24a05bedf98be5a7dd745e97cedd200a2122415a459145cd061b582598ff"),
    "wrong-comment": (1_607_656_636, "fec0ca6b7563b7b2a1e5e65f65eb8103e9bd6c04c53efe88d6f1e97662dee20f"),
    "missing-client": (1_607_293_758, "21f5a94c4d85f18064ac4be4bc61adc08e2f09bea24c1517616d42d17fe1ec48"),
    "missing-notices": (1_602_139_164, "2b906fc923e69f81018b2bce7430a38e57d070608dd88cf4cec802a142bde3d4"),
    "client-mode": (1_607_656_636, "b17c87a434d34eef1d07d52ba5b0036bcca75d298088ba84d858e8c7980590ee"),
    "client-machine": (1_607_656_636, "5c0e98e4b1f5cdcfa992aaae366517c08ac4db2b46b64ba6418f8ab656be7736"),
    "cef-machine": (1_607_656_636, "24e76b424c7bce740927ef9f8e62caa33e1e496bebfad5733cbb2871f66c455a"),
    "resource-content": (1_607_656_636, "1e95b54152e92a072fbed51270d4bd7ba32f0b73c676c4a9535ab8019af7f877"),
    "inventory-change": (1_607_656_637, "00dcedd7f13dbd87b8e0b2dd50e757ab5a474f93dfd68edf83e81426e25aacba"),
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
