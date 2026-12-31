"""Read-only reconciliation of one complete Linux CEF experiment against a pinned receipt.

A consistent negative observation is useful. Replaying receipts cannot grant
admission, authenticate a release, prove continuous monitoring or recreate
the disposable installation. Nothing in the supplied directory is executed.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import struct
import zlib

from control_diagnostics import tokens
from control_review import authorized_release, review
from offline_traffic import calibrated
import launch_scope
import offline_profile
from control_scenarios import accepted, actions
from distribution import regular, require
from installer_binary import PREFIX, PROFILE, TESTS
from installer_inputs import check_compiled
from probe import source_digests
from weston_evidence import check_observation
from runtime_image import CLIENT, HOST
from signed_package import NEXT, PREVIOUS, REVIEWED, VERSION
from x11_surface import HEIGHT, WIDTH, marker, png


BASE_SHA = "984c0fdf31d81cbc8adbeb4bbd3804d5c62cccc01c5e2d55e665774a7c1244bb"
NEXT_SHA = "6f242d140ec46fcc32b7dcdf9c5e67c72dc3615877b211c302e2488e4e63362a"
PAYLOAD = 1_607_105_801
ARCHIVE = 1_607_192_146
LAYOUTS = ("host", "direct")
MODES = ("Xvfb", "xwayland", "wayland")


def parse(data: bytes) -> dict:
    def unique(pairs):
        row = dict(pairs)
        require(len(row) == len(pairs), "duplicate receipt field")
        return row

    def number(text):
        value = float(text)
        require(math.isfinite(value), "non-finite receipt field")
        return value

    value = json.loads(data, object_pairs_hook=unique, parse_constant=number, parse_float=number)
    require(isinstance(value, dict), "missing receipt")
    return value


class Archive:
    def __init__(self, directory: Path):
        self.directory = directory.absolute()
        require(self.directory.resolve() == self.directory and self.directory.is_dir(),
                "expected a local report folder")
        self.names = set()

    def read(self, name: str, expected: str) -> bytes:
        require(re.fullmatch(r"[a-z0-9-]+\.(?:json|log|png)", name)
                and name not in self.names, "duplicate or invalid artifact")
        path = self.directory / name
        meta = regular(path)
        require(0 < meta.st_size <= 8 * 1024**2, "outside artifact size limit")
        with path.open("rb") as stream:
            data = stream.read(meta.st_size + 1)
        require(len(data) == meta.st_size and hashlib.sha256(data).hexdigest() == expected,
                "artifact digest mismatch")
        self.names.add(name)
        return data

    def finish(self):
        require(self.names == {path.name for path in self.directory.iterdir()},
                "unaccounted artifact")


def check_frame(data: bytes, row: dict, phase: str):
    """Only the QA observer's exact RGB encoding is supported."""
    require(row["observed"] is True and len(data) == row["bytes"] and 57 < len(data) < 2*1024**2
            and data[37:41] == b"IDAT" and phase in ("blank", "fixture"), "frame format")
    size = struct.unpack(">I", data[33:37])[0]
    require(size + 57 == len(data), "frame length")
    stride = 1 + WIDTH * 3
    decoder = zlib.decompressobj()
    try:
        scanlines = decoder.decompress(data[41:41+size], HEIGHT * stride + 1)
    except zlib.error as error:
        raise ValueError("invalid image") from error
    require(decoder.eof and not decoder.unused_data and len(scanlines) == HEIGHT * stride
            and scanlines[::stride] == bytes(HEIGHT), "unexpected image rows")
    pixels = b"".join(scanlines[i+1:i+stride] for i in range(0, len(scanlines), stride))
    require(png(pixels) == data and marker(pixels) is row["marker"] is (phase == "fixture"),
            "frame and marker do not match")


def check_log(text: str, action: str, base: str, update: str):
    name, markers = {
        "install": ("install_signed_candidate", ["ACTIVATED " + base]),
        "update": ("verify_signed_update", ["REFUSED missing", "REFUSED changed", "REFUSED link",
                                            "ROLLED_BACK " + update]),
        "replace": ("replacement::activate_replacement", ["REPLACED " + update]),
        "restore": ("replacement::rollback_replacement", ["RESTORED " + PREVIOUS]),
        "remove": ("uninstall_signed_candidate", ["REMOVED " + VERSION]),
    }[action]
    require(text.count("running 1 test") == 1 and text.count("test result:") == 1
            and "test result: ok. 1 passed; 0 failed; 0 ignored;" in text
            and text.count(PREFIX) == 1 and f"test {PREFIX}{name} ... " in text
            and re.findall(r"TAOMNI_CEF_QA_([^\r\n]+)", text) == markers
            and text.count("TAOMNI_CEF_QA_") == len(markers), "incomplete installer log")


def check_installer(directory: Archive, record: dict):
    source = source_digests()
    require(record["sources"] == source, "runner changed since capture")
    installer = record["installer"]
    require(installer["profileOverrides"] == list(PROFILE) and installer["fixtures"] == sorted(TESTS)
            and installer["manifestSha256"] == source["src-tauri/Cargo.toml"]
            and installer["lockSha256"] == source["src-tauri/Cargo.lock"]
            and re.fullmatch("[a-f0-9]{64}", installer["sha256"]), "installer build mismatch")
    check_compiled(installer["inputs"], source)
    directory.read("compile.log", installer["compileSha256"])


def verify_packages(directory: Archive, record: dict):
    """Shared installation checks. This function does not establish launch coverage."""
    require(record["platform"] == "x86_64"
            and record["stage"] == "complete" and record["sandboxGatePassed"] is False
            and all(record[field] is True for field in ("cleanup", "installationPassed", "restored")),
            "incomplete Linux run")
    check_installer(directory, record)
    build = record["candidate"]
    require(build["inventorySha256"] == REVIEWED and build["files"] == 234
            and build["bytes"] == PAYLOAD and build["candidate"] == "candidate-" + REVIEWED[:20],
            "candidate mismatch")
    for name, version, digest in (("base", VERSION, BASE_SHA), ("update", NEXT, NEXT_SHA)):
        entry = record[name]
        require(entry["sha256"] == digest and entry["version"] == version and entry["bytes"] == ARCHIVE
                and re.fullmatch("[0-9a-f]{64}", entry["envelopeSha256"]), "different package")
    for key, name in (("install", "install"), ("upgrade", "update"), ("uninstall", "remove")):
        entry = record[key]
        require(entry["action"] == name and entry["archive"] == BASE_SHA, "wrong installer operation")
        data = directory.read(name + ".log", entry["logSha256"])
        check_log(data.decode("utf8"), name, BASE_SHA, NEXT_SHA)
    require(record["upgrade"]["rejected"] == ["missing", "changed", "link"]
            and record["upgrade"]["rolledBack"] == NEXT_SHA, "unverified rollback")


def installation(directory: Archive, record: dict):
    require(record["schema"] == "linux-cef-qa-v2"
            and not {"gpuOrderControl", "displayBlankControl", "hostDisplayBlankControl", "blankOnly"}.intersection(record), "incomplete Linux run")
    requested = ("matrix", "loss", "x11", "nested")
    require(set(record["requested"]) == set(requested)
            and all(record["requested"][key] is True for key in requested), "partial Linux selection")
    verify_packages(directory, record)
    faults = [["missing", HOST], ["missing", CLIENT], ["machine", HOST], ["machine", CLIENT],
              ["machine", "libcef.so"], ["changed", "libcef.so"], ["symlink", "icudtl.dat"],
              ["hardlink", "resources.pak"], ["missing", "CREDITS.html"],
              ["quota", PAYLOAD - 1], ["rename", "existing-target"]]
    matrix = record["materialization"]
    require(matrix["activeUnchanged"] is True and matrix["bytes"] == PAYLOAD
            and matrix["rejected"] == faults, "incomplete fault controls")


def check_control(item: dict, raw: dict):
    failure = raw.get("failure")
    require((failure is None or isinstance(failure, str))
            and "failure" in item and item["failure"] == failure
            and type(raw["blankWindow"]) is bool and item["blank"] is raw["blankWindow"]
            and item["script"] is ("script" in raw["events"])
            and item["clean"] is (not raw["residueBeforeCleanup"] and not raw["forcedOwnerCleanup"]),
            "control summary mismatch")


def check_disruption(item: dict, raw: dict, passed: bool):
    require(item.get("passed") is passed, "loss outcome mismatch")
    observation = raw.get("failureObservation")
    if observation is not None:
        require(not passed and raw.get("failure") and isinstance(observation, dict)
                and set(observation) == {"first", "exits", "remaining"}
                and isinstance(observation["exits"], dict)
                and all(pid.isdecimal() and int(pid) > 2 and type(status) is int
                        for pid, status in observation["exits"].items()), "failure census mismatch")
        for name in ("first", "remaining"):
            ids = observation[name]
            require(isinstance(ids, list) and all(type(pid) is int and pid > 2 for pid in ids)
                    and sorted(set(ids)) == ids, "failure census IDs")
        require(json.dumps(observation, sort_keys=True) == json.dumps(item.get("failureObservation"), sort_keys=True),
                "changed failure census")
    for key in ("action", "topology", "scope", "stoppedEntry", "stoppedClient", "stoppedThreads", "timeout",
                "expiryMs", "failure", "exitMs", "failureObservation"):
        value = raw.get(key)
        require(key in item and type(item[key]) is type(value) and item[key] == value,
                "loss summary mismatch")


def controls(rows: list[dict]) -> dict:
    indexed = {(row["topology"], row["action"]): row for row in rows}
    require(len(rows) == len(indexed) and set(indexed) == {
        (layout, action) for layout in LAYOUTS for action in actions(layout)
    }, "wrong disruption matrix")
    return indexed


def case(directory: Archive, stem: str, item: dict, pointers: set[str], backend: str) -> dict:
    row = parse(directory.read(stem + ".json", item["receipt"]))
    require(row["packageSha256"] == BASE_SHA and row["topology"] == item["topology"]
            and row["backend"] == backend and re.fullmatch("[0-9a-f]{64}", row["activeSha256"]),
            "different runtime")
    require(offline_profile.valid(row.get("offlineProfile")) and offline_profile.valid(row.get("endProfile")),
            "incomplete offline profile")
    pointers.add(row["activeSha256"])
    require(len(pointers) == 1, "active version changed across controls")
    return row


def verify_display(archive: Archive, data: dict, item: dict, raw: dict, stem: str) -> list[str]:
    backend = item["backend"]
    check_control(item, raw)
    reasons = review(raw)
    require(raw["refusals"] == item["blockers"] == reasons
            and raw["fixtureReleased"] is item["fixtureReleased"]
            and raw["launchCounts"] == item["launchCounts"]
            and raw["requestGuards"] == item["requestGuards"]
            and raw["events"] == item["events"] and raw["frames"] == item["frames"]
            and raw["controlMs"] == item["controlMs"] and raw["exitCode"] == item["exit"]
            and tokens(raw["finalDiagnostics"]) == raw["diagnostics"] == item["diagnostics"]
            and raw["history"]["continuousObservation"] is False, "summary mismatch")
    if raw["fixtureReleased"]:
        require(backend != "wayland" and authorized_release(raw),
                "unauthorized fixture")
    if backend != "Xvfb":
        peers = {"Xvfb", "weston"} | ({"Xwayland"} if backend == "xwayland" else set())
        require(raw["display"]["backend"] == backend and set(raw["display"]["peers"]) == peers,
                "missing compositor evidence")
    if backend == "wayland" and data["westonTools"] is not None:
        check_observation(raw)
        require(raw["weston"]["tool"] == data["westonTools"], "changed compositor observer")
    else:
        require("weston" not in raw and "seatProof" not in raw, "unexpected observer")
    for phase, frame in raw["frames"].items():
        require(phase in ("blank", "fixture"), "wrong frame name")
        if frame["observed"]:
            image = archive.read(stem + "-" + phase + ".png", frame["sha256"])
            check_frame(image, frame, phase)
    return reasons


def verify_harness(data: dict) -> None:
    require(calibrated(data.get("loopbackControl")), "missing traffic control")
    require(launch_scope.valid(data.get("launchScopeControl")), "invalid process creation control")


def reconcile(directory: Path, expected: str) -> dict:
    archive = Archive(directory)
    data = parse(archive.read("receipt.json", expected))
    installation(archive, data)
    verify_harness(data)
    pointers = set()
    decisions = {}
    for backend in MODES:
        items = data["controls" if backend == "Xvfb" else "compositors"]
        entries = [row for row in items if row["backend"] == backend]
        require(len(items) == (2 if backend == "Xvfb" else 4)
                and len(entries) == 2 and {v["topology"] for v in entries} == set(LAYOUTS),
                "wrong control layouts")
        for item in entries:
            stem = ("" if backend == "Xvfb" else backend + "-") + item["topology"]
            raw = case(archive, stem, item, pointers, backend)
            require(not {"gpuOrderControl", "displayBlankControl", "hostDisplayBlankControl"}.intersection(raw.keys() | item.keys())
                    and not {"gpu-order-blank", "display-blank"}.intersection(raw["events"]),
                    "mixed blank comparison")
            reasons = verify_display(archive, data, item, raw, stem)
            decisions[stem] = reasons
    for key, prefix in (("standalonePassed", ("host", "direct")), ("compositorsPassed", ("wayland-", "xwayland-"))):
        clean = all(not issues for name, issues in decisions.items() if name.startswith(prefix))
        require(data[key] is clean, "inconsistent display outcome")
    failures = []
    for (layout, action), item in controls(data["loss"]).items():
        stem = layout + "-" + action
        raw = case(archive, stem, item, pointers, "Xvfb")
        passed = accepted(raw, layout, action)
        check_disruption(item, raw, passed)
        if not passed:
            failures.append(stem)
    require(data["lossPassed"] is (not failures), "inconsistent containment outcome")
    archive.finish()
    return {"receiptSha256": expected, "files": len(archive.names), "controls": decisions,
            "failedDisruptions": failures, "sandboxGatePassed": False}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("receipt_sha256", help="independent digest from the run record")
    args = parser.parse_args()
    print(json.dumps(reconcile(args.directory, args.receipt_sha256), indent=2))
