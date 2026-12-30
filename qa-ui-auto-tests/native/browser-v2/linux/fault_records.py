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
    "missing-host": (1_607_098_643, "c62dd0fce2b26edf6f43a686b48c97669c7f3dd9f74d406d26ee3fd7f80cdbd9"),
    "linked-client": (1_607_053_491, "23972d528e0decb2a3642e3a51c70ccfc84dc3ddb522d02bb368d5b545bee646"),
    "wrong-comment": (1_607_147_520, "1c22d411ca22410be173fe87e57eb8b836bf49b455bf25caa1324fc329817dbd"),
    "missing-client": (1_607_053_258, "5ffce50161d9d394219293dab9133e348daa0cf5846d2ccab1d1d1e06883adcf"),
    "missing-notices": (1_601_630_048, "326565371c2ae68e017f1e1136167532b0a103e23839ca1f74de8000d65c44a1"),
    "client-mode": (1_607_147_520, "3c9265f061d7469ce42cab22469d925fd944d87188613822b9daec3bbd89b023"),
    "client-machine": (1_607_147_520, "8942eed381cc239c5c355e0e5cd14b7caa64d57a09cb370cbf199e6e3c8b87f9"),
    "cef-machine": (1_607_147_520, "2889773678e25c2c562630c42ab8282ab4289c3a8de73e960cae971633a5b033"),
    "resource-content": (1_607_147_520, "7b0be003e7ff34301eaf12c97c6b2754e6b09459009ec291c823abccceceeda2"),
    "inventory-change": (1_607_147_521, "f9c57abb8ca7b12a8c789e6d92d80fe4526d10d44154317b4844c8a0a22b5544"),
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
