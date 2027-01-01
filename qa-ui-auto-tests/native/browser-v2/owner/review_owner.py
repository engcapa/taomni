"""Offline attribution for an already recorded desktop/engine ownership run."""
from __future__ import annotations

import re
from pathlib import Path

import build_owner
import service_scope
from run_owner import actions, blank_image, check, pair, phases, start_time
from distribution import require
from receipt_replay import (ARCHIVE, BASE_SHA, NEXT_SHA, Archive, check_installer,
                            check_log, parse)
from signed_package import NEXT, PROFILE, REVIEWED, VERSION


def sha(value: str):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def selection(data: dict) -> list:
    require(data["schema"] == "taomni-linux-owner-v6" and type(data["displayOnly"]) is bool
            and data["complete"] is True and data["cleanup"] is True
            and data["fixtureReleased"] is False and data["sandboxGatePassed"] is False
            and not {"refused", "controls", "blankOnly", "loss", "compositors", "installationPassed",
                     "standalonePassed", "gpuOrderControl", "hostDisplayBlankControl", "displayBlankControl"}.intersection(data),
            "mixed or incomplete desktop experiment")
    modes = ([] if data["displayOnly"] else ["host", "direct"]) + ["host-display-blank", "display-blank"]
    expected = [(mode, action) for mode in modes for action in actions(mode)]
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
    require(desktop["stagedSupport"] is True and desktop["inventory"] == REVIEWED and desktop["harness"] == build_owner.harness()
            and desktop["sources"] == build_owner.sources(build_owner.ROOT)
            and build_owner.compiler_supported(desktop["rustc"], desktop.get("compilerEvidence"))
            and sha(desktop["owner"])
            and native["identifier"] == PROFILE and sha(native["source_sha256"])
            and sha(native["binary_sha256"]) and desktop["owner"] != native["binary_sha256"]
            and desktop["archives"].keys() == {"libc", "taomni_lib", "sha2"}
            and all(sha(v) for v in desktop["archives"].values()), "unverified desktop build")


def order(mode: str, action: str, launches: list) -> None:
    expected = phases(mode, action)
    require(isinstance(launches, list) and tuple(r["phase"] for r in launches) == expected,
            "wrong launch sequence")
    for item in launches:
        require(item["watchdog"] is True and item["boundToDesktop"] is True
                and item["entryMatched"] is True and item["cefInDesktop"] is False
                and type(item["tracked"]) is type(item["exited"]) is int
                and 4 <= item["tracked"] == item["exited"] <= 128
                and all((phase in item) == (phase == item["phase"]) for phase in ("closed", "lost")),
                "incomplete teardown evidence")


def review(directory: Path, expected: str):
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    rows = selection(data)
    installation(archive, data)
    pointers = set()
    seen = set()
    sockets = {}
    guardians = {}
    tracked = []
    for row in rows:
        mode = row["mode"]
        label = mode + "-" + row["action"]
        frame = row["view"]
        require(row["unrelatedSurvived"] is True and row["fixtureReleased"] is False
                and sha(row["activation"]) and frame["viewable"] is True and frame["ownerMatched"] is True
                and type(frame["width"]) is type(frame["height"]) is int
                and 800 <= frame["width"] <= 1440 and 500 <= frame["height"] <= 900,
                "incomplete owner evidence")
        pointers.add(row["activation"])
        archive.read(label + ".log", row["desktopLog"])
        order(mode, row["action"], row["launches"])
        previous = 0
        for index, generation in enumerate(row["launches"]):
            stem = label + ("-again" if index else "")
            phase = generation["phase"]
            require(generation["blank"] not in seen, "reused control")
            seen.add(generation["blank"])
            tracked.append(generation["tracked"])
            opened = parse(archive.read(stem + "-blank.json", generation["blank"]))
            check(opened, mode, "blank")
            current = start_time(opened)
            require(current > previous, "reused launch generation")
            previous = current
            sockets[stem] = {k: v.count("split") for k, v in opened["serviceSockets"].items()}
            if mode in ("host-display-blank", "display-blank"):
                guardians[stem] = {role: sum(s["pidGuards"][role] for s in opened["samples"])
                                   for role in ("gpu-process", "network")}
            require(archive.read(stem + "-blank.png", opened["desktopBlank"]["sha256"]) == blank_image(),
                    "incorrect observed desktop QA frame")
            if phase != "kill":
                stopped = parse(archive.read(f"{stem}-{phase}.json", generation[phase]))
                check(stopped, mode, phase)
                pair(opened, stopped, phase)
    require(len(pointers) == 1, "activation changed across launches")
    archive.finish()
    return {"guardedObservations": guardians, "serviceObservations": sockets,
            "files": len(archive.names), "launches": len(tracked), "displayOnly": data["displayOnly"],
            "fixtureReleased": False, "sandboxGatePassed": False, "tracked": tracked,
            "reopened": sum(row["action"] == "recover" for row in rows)}


if __name__ == "__main__":
    import json
    import sys
    print(json.dumps(review(Path(sys.argv[1]), sys.argv[2]), sort_keys=True))
