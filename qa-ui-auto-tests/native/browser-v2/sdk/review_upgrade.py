"""Reconcile cold SDK transitions independently of the installer and live host."""
from __future__ import annotations

import json
from pathlib import Path
import sys

import review_sdk as sdk
import run_sdk
import run_upgrade
import sdk_bundle as bundle
import service_scope
import service_view
import zygote_scope
from distribution import require
from receipt_replay import Archive, check_installer, parse
from review_owner import sha
from run_owner import blank_image, check, pair, start_time


def transitions(data: dict) -> tuple:
    require(data["schema"] == run_upgrade.SCHEMA and data["complete"] is True
            and data["cleanup"] is True and data["sandboxGatePassed"] is False
            and data["fixtureReleased"] is False and data["sdk"] == run_sdk.sdk_sources()
            and [s["stage"] for s in data["stages"]] == list(run_upgrade.STAGES)
            and not {"runs", "refused", "fixture", "controls", "installationPassed"}.intersection(data),
            "incomplete SDK upgrade")
    window = data["window"]
    before, after, until = (window[k] for k in ("before", "after", "until"))
    require(all(type(t) is int and t > 0 for t in (before, after, until))
            and before <= until - run_upgrade.WINDOW <= after < until
            and after - before <= 3600, "invalid or renewed SDK rollback period")
    proof = []
    for label, pin in (("base", bundle.DISPLAY), ("update", bundle.CPU)):
        item = data[label]
        require(item["version"] == pin.version and item["sha256"] == pin.archive
                and type(item["bytes"]) is int and item["bytes"] == pin.size
                and sha(item["envelopeSha256"]), "different replacement archive")
        proof.append(item["envelopeSha256"])
    require(proof[0] != proof[1], "shared SDK envelope")
    sequence = ((bundle.DISPLAY, proof[0], None), (bundle.CPU, proof[1], until),
                (bundle.DISPLAY, proof[0], until))
    for stage, (pin, envelope, expiry) in zip(data["stages"], sequence, strict=True):
        bound = bundle.identity(pin, envelope, expiry)
        require(stage["bound"] == bound and stage["runtime"] == "linux-" + pin.archive[:20]
                and stage["retained"] is True and stage["launch"]["activation"] == bound["pointer"],
                "wrong active version, data loss or changed rollback interval")
    desktops = [stage["desktop"] for stage in data["stages"]]
    expected = [bundle.DISPLAY.inventory, bundle.CPU.inventory]
    require(sha(data["profileState"]) and all(
        stage["launch"]["profileState"] == data["profileState"] for stage in data["stages"]),
        "changed Core profile during SDK replacement")
    require(sha(data["linked"]) and all(
        item["owner"] == data["linked"] and item["inventories"] == expected
        and item == dict(desktops[0], inventory=pin.inventory)
        for item, (pin, _, _) in zip(desktops, sequence, strict=True)), "different desktop on cold SDK transition")
    return sequence


def review(directory: Path, expected: str) -> dict:
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    sequence = transitions(data)
    require(sha(data["qaPublicKeySha256"]) and service_scope.valid(data["guardKernel"]),
            "unverified SDK installation")
    check_installer(archive, data)
    for key, action in (("install", "install"), ("upgrade", "upgrade"),
                        ("rollback", "rollback"), ("uninstall", "remove")):
        step = data[key]
        require(step["action"] == action, "unexpected SDK installer step")
        sdk.install_log(archive.read(action + ".log", step["logSha256"]).decode("utf8"),
                        action, bundle.DISPLAY)
    launches, starts = [], []
    for stage, (pin, _, expiry) in zip(data["stages"], sequence, strict=True):
        info = stage["desktop"]
        sdk.check_desktop(info, pin, pair=True)
        launch = stage["launch"]
        sdk.evidence(launch, pin, until=expiry, profile=data["profileState"])
        require(launch["action"] == "close" and "reopened" not in launch,
                "unexpected upgrade or rollback interruption")
        label = "sdk-" + stage["stage"]
        archive.read(label + ".log", launch["desktopLog"])
        blank = parse(archive.read(label + "-blank.json", launch["blank"]))
        closed = parse(archive.read(label + "-closed.json", launch["closed"]))
        check(blank, pin.mode, "blank")
        check(closed, pin.mode, "closed")
        pair(blank, closed)
        browser = blank["desktopBlank"]["owner"]
        nested = zygote_scope.replay(blank, browser)
        require(launch["guardsComplete"] is True and service_view.checked(blank, browser)
                and type(launch["nestedZygoteSamples"]) is int and launch["nestedZygoteSamples"] == nested
                and archive.read(label + "-blank.png", blank["desktopBlank"]["sha256"]) == blank_image(),
                "incomplete desktop observations")
        starts.append(start_time(blank))
        launches.append(dict(stage=stage["stage"], version=pin.version, tracked=launch["tracked"],
                             desktopReadPixels=launch["desktopReadPixels"], nestedZygoteSamples=nested))
    require(len(starts) == 3 and starts == sorted(set(starts)), "replayed SDK version")
    archive.finish()
    return dict(files=len(archive.names), launches=launches, stableDesktop=data["linked"],
                stableProfile=data["profileState"], sandboxGatePassed=False, fixtureReleased=False, retained=True)


if __name__ == "__main__":
    print(json.dumps(review(Path(sys.argv[1]), sys.argv[2]), sort_keys=True))
