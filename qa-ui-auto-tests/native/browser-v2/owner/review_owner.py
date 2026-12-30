"""Offline attribution for an already recorded desktop/engine ownership run."""
from __future__ import annotations

import re
from pathlib import Path

import build_owner
import service_scope
from run_owner import blank_image, check
from distribution import require
from receipt_replay import (ARCHIVE, BASE_SHA, NEXT_SHA, Archive, check_installer,
                            check_log, parse)
from signed_package import NEXT, PROFILE, REVIEWED, VERSION


def sha(value: str):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def selection(data: dict) -> list:
    require(data["schema"] == "taomni-linux-owner-v4" and type(data["displayOnly"]) is bool
            and data["complete"] is True and data["cleanup"] is True
            and data["fixtureReleased"] is False and data["sandboxGatePassed"] is False
            and not {"refused", "controls", "blankOnly", "loss", "compositors", "installationPassed",
                     "standalonePassed", "gpuOrderControl", "hostDisplayBlankControl", "displayBlankControl"}.intersection(data),
            "mixed or incomplete desktop experiment")
    modes = ([] if data["displayOnly"] else ["host", "direct"]) + ["host-display-blank", "display-blank"]
    expected = [(mode, action) for mode in modes for action in ("close", "kill")]
    require([(row["mode"], row["action"]) for row in data["runs"]] == expected,
            "incomplete desktop observation matrix")
    return data["runs"]


def installation(archive: Archive, data: dict):
    check_installer(archive, data)
    require(service_scope.valid(data["guardKernel"]), "missing guardian calibration")
    require(sha(data["qaPublicKeySha256"]) and data["inventory"] == REVIEWED, "unknown QA build")
    for name, expected, version in (("base", BASE_SHA, VERSION), ("update", NEXT_SHA, NEXT)):
        entry = data[name]
        require(entry["sha256"] == expected and entry["bytes"] == ARCHIVE
                and entry["version"] == version and sha(entry["envelopeSha256"]), "unexpected archive")
    for field, action in (("install", "install"), ("uninstall", "remove")):
        step = data[field]
        require(step["action"] == action and step["archive"] == BASE_SHA, "wrong installer step")
        log = archive.read(action + ".log", step["logSha256"])
        check_log(log.decode("utf8"), action, BASE_SHA, NEXT_SHA)
    desktop = data["desktop"]
    native = desktop["qaDesktop"]
    require(desktop["inventory"] == REVIEWED and desktop["harness"] == build_owner.harness()
            and desktop["sources"] == build_owner.sources(build_owner.ROOT)
            and desktop["rustc"].startswith("rustc 1.94.") and sha(desktop["owner"])
            and native["identifier"] == PROFILE and sha(native["source_sha256"])
            and sha(native["binary_sha256"]) and desktop["owner"] != native["binary_sha256"]
            and desktop["archives"].keys() == {"libc", "taomni_lib", "sha2"}
            and all(sha(v) for v in desktop["archives"].values()), "unverified desktop build")


def pair(before: dict, after: dict) -> None:
    require(after["events"] == before["events"] + ["close-sent", "stopped", "exited"]
            and after["timeline"][:-3] == before["timeline"]
            and all(after[k] == v for k, v in before.items() if k not in ("events", "timeline")),
            "mismatched stop receipt")


def review(directory: Path, expected: str):
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    rows = selection(data)
    installation(archive, data)
    pointers = set()
    seen = set()
    sockets = {}
    guardians = {}
    for row in rows:
        mode = row["mode"]
        normal = row["action"] == "close"
        stem = mode + "-" + row["action"]
        frame = row["view"]
        require(row["watchdog"] is True and row["boundToDesktop"] is True
                and row["entryMatched"] is True and row["unrelatedSurvived"] is True
                and row["cefInDesktop"] is False and row["fixtureReleased"] is False
                and type(row["tracked"]) is type(row["exited"]) is int
                and 4 <= row["tracked"] == row["exited"] <= 128
                and ("closed" in row) == normal and sha(row["activation"])
                and frame["viewable"] is True and frame["ownerMatched"] is True
                and type(frame["width"]) is type(frame["height"]) is int
                and 800 <= frame["width"] <= 1440 and 500 <= frame["height"] <= 900,
                "incomplete owner evidence")
        pointers.add(row["activation"])
        archive.read(stem + ".log", row["desktopLog"])
        require(row["blank"] not in seen, "reused control")
        seen.add(row["blank"])
        opened = parse(archive.read(stem + "-blank.json", row["blank"]))
        check(opened, mode, "blank")
        sockets[stem] = {k: v.count("split") for k, v in opened["serviceSockets"].items()}
        if mode in ("host-display-blank", "display-blank"):
            guardians[stem] = {role: sum(s["pidGuards"][role] for s in opened["samples"])
                               for role in ("gpu-process", "network")}
        require(archive.read(stem + "-blank.png", opened["desktopBlank"]["sha256"]) == blank_image(),
                "incorrect observed desktop QA frame")
        if normal:
            closed = parse(archive.read(stem + "-closed.json", row["closed"]))
            check(closed, mode, "closed")
            pair(opened, closed)
    require(len(pointers) == 1, "activation changed across launches")
    archive.finish()
    return {"guardedObservations": guardians, "serviceObservations": sockets,
            "files": len(archive.names), "launches": len(rows), "displayOnly": data["displayOnly"],
            "fixtureReleased": False, "sandboxGatePassed": False,
            "tracked": [row["tracked"] for row in rows]}


if __name__ == "__main__":
    import json
    import sys
    print(json.dumps(review(Path(sys.argv[1]), sys.argv[2]), sort_keys=True))
