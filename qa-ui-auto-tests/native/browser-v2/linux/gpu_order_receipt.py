"""Verify one signed blank-only GPU order comparison. Never a Native launch input."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from distribution import require
from receipt_replay import Archive, MODES, case, parse, verify_display, verify_harness, verify_packages


SCHEMA = "linux-cef-qa-gpu-order-blank-v1"
DISPLAY = "linux-cef-qa-display-blank-v1"
EVENTS = ["gpu-order-blank", "initialized", "blank", "close-sent", "stopped", "exited"]


def check_selection(data: dict, *, display=False):
    flags = data["requested"]
    key = "displayBlankControl" if display else "gpuOrderControl"
    require(type(display) is bool and data["schema"] == (DISPLAY if display else SCHEMA)
            and {"gpuOrderControl", "displayBlankControl", "hostDisplayBlankControl"}.intersection(data) == {key} and data[key] is True
            and data["sandboxGatePassed"] is False
            and not {"controls", "compositors", "materialization", "loss", "lossPassed",
                     "standalonePassed", "compositorsPassed"}.intersection(data)
            and flags.keys() == {"matrix", "x11", "loss", "nested"}
            and all(flag is False for flag in flags.values()), "mixed GPU diagnostic")
    entries = data["blankOnly"]
    require(len(entries) == len(MODES)
            and [row["backend"] for row in entries] == list(MODES)
            and all(row["topology"] == "direct" for row in entries), "wrong diagnostic scope")


def blank_frame(frame: dict) -> bool:
    if frame.get("observed") is True:
        return frame.get("marker") is False
    return (frame.keys() == {"observed", "owner", "reason"} and frame["observed"] is False
            and type(frame["owner"]) is int and frame["owner"] > 1
            and frame["reason"] == "unverified-x11-surface")


def check_blank(raw: dict, reasons: list[str], *, display=False):
    events = raw["events"]
    key = "displayBlankControl" if display else "gpuOrderControl"
    expected = ["display-blank", *EVENTS[1:]] if display else EVENTS
    veto = "blank-only-display" if display else "blank-only-gpu-order"
    require({"gpuOrderControl", "displayBlankControl", "hostDisplayBlankControl"}.intersection(raw) == {key}
            and raw[key] is True and veto in reasons
            and raw["topology"] == "direct" and raw["fixtureReleased"] is False
            and set(raw["frames"]) <= {"blank"}
            and events == expected[:len(events)]
            and all(blank_frame(frame) for frame in raw["frames"].values())
            and (len(events) == len(EVENTS) or raw.get("failure") is not None)
            and (raw.get("lateCommand") or {}).get("event") != "fixture",
            "not a blank-only session")


def reconcile(directory: Path, expected: str, *, display=False) -> dict:
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    check_selection(data, display=display)
    verify_harness(data)
    verify_packages(archive, data)
    pointers = set()
    sessions = {}
    for item in data["blankOnly"]:
        backend = item["backend"]
        stem = ("" if backend == "Xvfb" else backend + "-") + "direct"
        raw = case(archive, stem, item, pointers, backend)
        reasons = verify_display(archive, data, item, raw, stem)
        check_blank(raw, reasons, display=display)
        # Count observed states. Eight threads do not identify a particular
        # implementation and a log token does not prove kernel enforcement.
        roles = [r for sample in raw["samples"] for r in sample["roles"]]
        rows = [r for r in roles if r["role"] == "gpu-process"]
        network = [r for r in roles if r.get("displayNetworkCommand") is True]
        require(not network or (display and all(
            r["role"] == r["serviceSandbox"] == "network" and r["unsafeSwitches"] == ["--use-gl"]
            and r["unsafeOption"] is True and r.get("displayProbeCommand") is False
            for r in network)), "unexpected diagnostic network command")
        baseline = raw["baseline"]["filters"]
        observed = [r for r in rows if r.get("displayProbeCommand") is True]
        require(not observed or (display and all(
            r["unsafeOption"] is True and r["unsafeSwitches"] == ["--use-gl"]
            and r["softwareDriverRequested"] is False and r["gpuFailureFatal"] is False
            for r in observed)), "display command escaped its diagnostic scope")
        sessions[backend] = {
            "authenticated": bool(raw["events"]), "pongs": raw["pongs"],
            "gpuSamples": len(rows), "additionalFilter": sum(r["filters"] > baseline for r in rows),
            "displayCommandWithFatal": len(observed), "displayNetworkCommands": len(network),
            "networkAdditionalFilter": sum(r["filters"] > baseline for r in network),
            "networkRestartLogged": "chromium:network-restart" in reasons,
            "swiftShaderWithFatal": sum(r.get("gpuFailureFatal") is True for r in rows),
            "threadFailureLogged": "chromium:gpu-sandbox-threads" in reasons,
            "fixtureReleased": False,
        }
    archive.finish()
    return {"receiptSha256": expected, "files": len(archive.names), "sessions": sessions,
            "schema": data["schema"], "sandboxGatePassed": False}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("receipt_sha256")
    parser.add_argument("--display-blank", action="store_true", help="verify the separate no-GL display comparison")
    args = parser.parse_args()
    print(json.dumps(reconcile(args.directory, args.receipt_sha256, display=args.display_blank), indent=2))
