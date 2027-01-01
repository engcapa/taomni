"""Reconcile signed, blank CPU SDK runs on two private Linux desktops."""
from __future__ import annotations

import json
from pathlib import Path
import sys

import review_sdk as sdk
import run_sdk
import sdk_bundle as bundle
import sdk_seats
import service_view
import weston_build
import zygote_scope
from distribution import require
from receipt_replay import Archive, parse
from review_owner import sha
from run_owner import blank_image, check, pair, start_time


def number(value, minimum=1) -> bool:
    return type(value) is int and value >= minimum


def desktop(row: dict, backend: str):
    seat = row["seat"]
    display = seat["display"]
    wayland = backend == "wayland"
    peers = display["peers"]
    require(backend in sdk_seats.BACKENDS and display["backend"] == backend
            and display["seat"] == "Xvfb" and display["renderer"] == "pixman"
            and sha(display["interfacesSha256"]) and ("observer" in seat) is wayland
            and set(peers) == {"weston", "Xvfb"} | (set() if wayland else {"Xwayland"}),
            "unexpected compositor evidence")
    for item in peers.values():
        require(sha(item["sha256"]) and number(item["pid"], 2) and number(item["namespacePid"], 2)
                and number(item["start"]) and number(item["socketInode"]), "invalid compositor peer")
    for key in ("pid", "namespacePid", "socketInode"):
        require(len({item[key] for item in peers.values()}) == len(peers), "repeated compositor peer")
    if wayland:
        sensor = seat["observer"]
        tools = sensor["tool"]
        require(number(sensor["compositorPid"], 2) and sensor["compositorPid"] == peers["weston"]["pid"]
                and number(sensor["compositorStart"]) and sensor["compositorStart"] == peers["weston"]["start"]
                and number(sensor["readySeq"], 3) and sensor["readySeq"] <= 600
                and tools["header"] == weston_build.HEADER and sha(tools["client"]) and sha(tools["module"]),
                "missing calibrated Wayland observer")
    owner = seat["owner"]
    points = seat["points"]
    require(number(owner["pid"], 2) and all(owner["pid"] != v["pid"] for v in peers.values())
            and number(owner["local"], 2) and number(owner["start"])
            and len(points) == 3, "incomplete live desktop observations")
    last = 0
    seq = seat["observer"]["readySeq"] if wayland else 0
    for point in points:
        require(set(point) == {"monotonicNs", "width", "height"} | ({"seq", "object"} if wayland else set())
                and number(point["monotonicNs"], last + 1)
                and all(number(point[k]) and point[k] == row["view"][k] for k in ("width", "height")),
                "replayed or inconsistent desktop view")
        last = point["monotonicNs"]
        if wayland:
            require(number(point["object"]) and point["object"] == points[0]["object"]
                    and number(point["seq"], seq + 1), "changed or repeated surface")
            seq = point["seq"]


def review(directory: Path, expected: str) -> dict:
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    require(data["schema"] == sdk_seats.SCHEMA and data["complete"] is True and data["cleanup"] is True
            and data["inventory"] == bundle.CPU.inventory and data["sdk"] == run_sdk.sdk_sources()
            and data["sandboxGatePassed"] is False and data["fixtureReleased"] is False
            and len(data["runs"]) == len(sdk_seats.BACKENDS)
            and not {"refused", "stages", "fixture", "controls", "installationPassed"}.intersection(data),
            "incomplete SDK platform run")
    sdk.installation(archive, data)
    results = {}
    last_time = last_start = 0
    for mode, row in zip(sdk_seats.BACKENDS, data["runs"], strict=True):
        require(row["action"] == "close" and "reopened" not in row, "unexpected SDK disruption")
        sdk.evidence(row, bundle.CPU, platform=True)
        desktop(row, mode)
        label = "sdk-" + mode
        archive.read(label + ".log", row["desktopLog"])
        blank = parse(archive.read(label + "-blank.json", row["blank"]))
        closed = parse(archive.read(label + "-closed.json", row["closed"]))
        check(blank, bundle.CPU.mode, "blank")
        check(closed, bundle.CPU.mode, "closed")
        pair(blank, closed)
        pid = blank["desktopBlank"]["owner"]
        nested = zygote_scope.replay(blank, pid)
        seat = row["seat"]
        require(row["guardsComplete"] is True and service_view.checked(blank, pid)
                and type(row["nestedZygoteSamples"]) is int and row["nestedZygoteSamples"] == nested
                and seat["points"][0]["monotonicNs"] > last_time
                and last_start < seat["owner"]["start"] < start_time(blank)
                and archive.read(label + "-blank.png", blank["desktopBlank"]["sha256"]) == blank_image(),
                "unconfirmed or repeated activation")
        last_time, last_start = seat["points"][-1]["monotonicNs"], start_time(blank)
        results[mode] = dict(tracked=row["tracked"], desktopReadPixels=True, nestedZygoteSamples=nested,
                             width=row["view"]["width"], height=row["view"]["height"])
    archive.finish()
    return dict(files=len(archive.names), desktops=results, sandboxGatePassed=False, fixtureReleased=False)


if __name__ == "__main__":
    print(json.dumps(review(Path(sys.argv[1]), sys.argv[2]), sort_keys=True))
