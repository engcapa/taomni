"""Verify one SDK-bound desktop observation without executing the plugin."""
from __future__ import annotations

import json
from pathlib import Path
import re
import sys

import run_sdk
import sdk_bundle as bundle
import build_owner
import service_scope
import service_view
import zygote_scope
from distribution import require
from installer_binary import PREFIX
from receipt_replay import Archive, check_installer, parse
from review_owner import sha
from run_owner import blank_image, check, pair, start_time
from signed_package import PROFILE


def selection(data: dict) -> list:
    pin = bundle.pinned(data["inventory"])
    require(data["schema"] == run_sdk.SCHEMA and data["complete"] is True
            and data["cleanup"] is True and data["sandboxGatePassed"] is False
            and data["fixtureReleased"] is False and data["sdk"] == run_sdk.sdk_sources()
            and data["inventory"] == pin.inventory and sha(pin.inventory)
            and not {"refused", "blankOnly", "displayOnly", "standalonePassed",
                     "installationPassed", "fixture", "controls"}.intersection(data)
            and [item["action"] for item in data["runs"]] == list(run_sdk.ACTIONS),
            "incomplete SDK comparison")
    return data["runs"]


def install_log(text: str, action: str, pin: bundle.Pin) -> None:
    case, marker = {"install": ("install_sdk_candidate", "ACTIVATED " + pin.archive),
                    "remove": ("uninstall_sdk_candidate", "REMOVED " + pin.version),
                    "upgrade": ("replacement::activate_sdk_upgrade", "REPLACED " + bundle.CPU.archive),
                    "rollback": ("replacement::rollback_sdk_upgrade", "RESTORED " + bundle.DISPLAY.inventory)}[action]
    require(text.count("running 1 test") == text.count("test result:") == text.count(PREFIX) == 1
            and f"test {PREFIX}{case} ... " in text
            and "test result: ok. 1 passed; 0 failed; 0 ignored;" in text
            and re.findall(r"TAOMNI_CEF_QA_([^\r\n]+)", text) == [marker]
            and text.count("TAOMNI_CEF_QA_") == 1, "incorrect SDK installer operation")


def installation(archive: Archive, data: dict) -> None:
    check_installer(archive, data)
    pin = bundle.pinned(data["inventory"])
    base = data["base"]
    require(service_scope.valid(data["guardKernel"]) and sha(data["qaPublicKeySha256"])
            and base["version"] == pin.version and base["sha256"] == pin.archive and sha(pin.archive)
            and base["bytes"] == pin.size and sha(base["envelopeSha256"]),
            "unrecognized signed SDK archive")
    require(data["bound"] == bundle.identity(pin, base["envelopeSha256"]),
            "inconsistent desktop activation")
    for field, action in (("install", "install"), ("uninstall", "remove")):
        step = data[field]
        require(step["action"] == action, "wrong SDK installer step")
        install_log(archive.read(action + ".log", step["logSha256"]).decode("utf8"), action, pin)
    check_desktop(data["desktop"], pin)


def check_desktop(desktop: dict, pin: bundle.Pin, *, pair=False) -> None:
    require(("inventories" in desktop) is pair and (not pair or desktop["inventories"] == [
        bundle.DISPLAY.inventory, bundle.CPU.inventory]), "crossed SDK desktop scopes")
    native = desktop["qaDesktop"]
    require(desktop["stagedSupport"] is True and desktop["inventory"] == pin.inventory and desktop["harness"] == build_owner.harness()
            and desktop["sources"] == build_owner.sources(build_owner.ROOT)
            and desktop["rustc"].startswith("rustc 1.94.") and sha(desktop["owner"])
            and native["identifier"] == PROFILE and sha(native["source_sha256"])
            and sha(native["binary_sha256"]) and desktop["owner"] != native["binary_sha256"]
            and desktop["archives"].keys() == {"libc", "taomni_lib", "sha2", "taomni_profile_locks",
                                               "taomni_plugin_api", "serde_json", "base64", "minisign_verify"}
            and all(sha(v) for v in desktop["archives"].values()), "unexpected SDK desktop")


def evidence(row: dict, pin: bundle.Pin, *, until: int | None = None, platform=False,
             profile: str | None = None) -> None:
    require(("seat" in row) is platform and ("profileState" in row) == (profile is not None)
            and (profile is None or (not platform and sha(profile) and profile == row["profileState"])),
            "SDK comparison from another display or profile protocol")
    view = row["view"]
    require(row["action"] in run_sdk.ACTIONS and row["activation"] == bundle.pointer(pin, until)
            and row["desktopReadPixels"] is (pin in (bundle.OFFSCREEN, bundle.CPU))
            and row["cefInDesktop"] is False and row["fixtureReleased"] is False
            and type(row["tracked"]) is type(row["exited"]) is int
            and 4 <= row["tracked"] == row["exited"] <= 128
            and all(row[key] is True for key in ("watchdog", "boundToDesktop", "entryMatched",
                                                 "profileLocked", "rpcOpen", "desktopVerified", "unrelatedSurvived"))
            and view["viewable"] is True and view["ownerMatched"] is True
            and type(view["width"]) is type(view["height"]) is int
            and 800 <= view["width"] <= 1440 and 500 <= view["height"] <= 900,
            "unconfirmed SDK lifecycle")
    for key, expected in (("desktopGone", row["action"] == "kill-desktop"),
                          ("lossDetected", row["action"] in run_sdk.LOSSES),
                          ("desktopAvailable", row["action"] != "kill-desktop"),
                          ("profileReleased", row["action"] != "kill-desktop")):
        require((row.get(key) is True) if expected else (key not in row), "contradictory SDK loss")
    require(("died" in row) == (row["action"] == "kill-engine")
            and ("died" not in row or sha(row["died"]))
            and ("closed" in row) == (row["action"] in run_sdk.CLOSES)
            and ("closed" not in row or sha(row["closed"])) and "lost" not in row,
            "unexpected terminal receipt")


def attempts(row: dict, pin: bundle.Pin) -> tuple[dict, ...]:
    evidence(row, pin)
    if row["action"] not in run_sdk.REOPENS:
        require("reopened" not in row, "unexpected SDK replay")
        return (row,)
    next_run = row.get("reopened")
    require(isinstance(next_run, dict) and next_run.get("action") == "close"
            and next_run.get("activation") == row["activation"]
            and next_run.get("view") == row["view"] and sha(row.get("blank"))
            and sha(next_run.get("blank")) and next_run["blank"] != row["blank"]
            and next_run.get("closed") != row.get("closed")
            and "reopened" not in next_run and "desktopLog" not in next_run,
            "missing fresh SDK launch on the same desktop")
    evidence(next_run, pin)
    return row, next_run


def review(directory: Path, expected: str) -> dict:
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    rows = selection(data)
    pin = bundle.pinned(data["inventory"])
    installation(archive, data)
    pointers = set()
    starts, blanks = [], set()
    guards, tracked, nested = {}, {}, {}
    for row in rows:
        action = row["action"]
        archive.read(f"sdk-{action}.log", row["desktopLog"])
        for index, launch in enumerate(attempts(row, pin)):
            key = action + ("-again" if index else "")
            label = "sdk-" + key
            pointers.add(launch["activation"])
            blanks.add(launch["blank"])
            blank = parse(archive.read(label + "-blank.json", launch["blank"]))
            check(blank, pin.mode, "blank")
            starts.append(start_time(blank))
            guards[key] = service_view.checked(blank, blank["desktopBlank"]["owner"])
            tracked[key] = launch["tracked"]
            nested[key] = zygote_scope.replay(blank, blank["desktopBlank"]["owner"])
            require(type(launch["nestedZygoteSamples"]) is int and launch["nestedZygoteSamples"] == nested[key],
                    "changed zygote scope")
            require(launch["guardsComplete"] is guards[key]
                    and archive.read(label + "-blank.png", blank["desktopBlank"]["sha256"]) == blank_image(),
                    "unverified SDK blank")
            if launch["action"] in run_sdk.CLOSES:
                closed = parse(archive.read(label + "-closed.json", launch["closed"]))
                check(closed, pin.mode, "closed")
                pair(blank, closed)
            if launch["action"] == "kill-engine":
                dead = parse(archive.read(label + "-died.json", launch["died"]))
                check(dead, pin.mode, "died")
                pair(blank, dead, "died")
    require(len(pointers) == 1 and len(blanks) == len(starts) == 8
            and starts == sorted(set(starts)), "reused or changed SDK activation")
    archive.finish()
    return {"files": len(archive.names), "guards": guards, "version": pin.version, "archive": pin.archive,
            "desktopReadPixels": pin in (bundle.OFFSCREEN, bundle.CPU), "reopened": 3, "tracked": tracked, "nestedZygoteSamples": nested,
            "fixtureReleased": False, "sandboxGatePassed": False}


if __name__ == "__main__":
    print(json.dumps(review(Path(sys.argv[1]), sys.argv[2]), sort_keys=True))
