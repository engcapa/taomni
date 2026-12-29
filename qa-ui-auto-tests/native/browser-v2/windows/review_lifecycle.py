"""Read one archived Windows CEF QA run and report evidence consistency.

Provide independent build and controller digests to review a successful run.
Without them, only diagnostic review is possible. The result cannot authorize
a launch, attest a signature or trust store, or decide the CEF gate.
"""
from __future__ import annotations

import argparse
from hashlib import sha256
from io import BytesIO
import json
import math
from pathlib import Path
import re
import stat
import struct
import zlib

from PIL import Image

from candidate import QA_IMAGES, VENDOR, require
from engine_protocol import fixture_pixels
from lifecycle_trace import DENIED, ERROR_FIELDS, INVALID, REJECTED, review_success, unsigned
from probe_modes import MODES, validate_modes
from service_labels import NETWORK
from source_evidence import (
    RUNNER_TYPES, VERIFIERS, controller_digest, recorded_build, regular_file, source_changes,
    unique_object, validate_sources,
)

PINS = ("buildReceiptSha256", "controllerSha256", "archiveSha256")
PHASES = {"runtime-access", "verify-runtime", "seed-profile", "verify-access", "prepare-job",
          "verify-controller", "observe-job", "launch", "starting", "checking", "loading",
          "closing", "cleanup", "verify-job", "verify-profile", "verify-code", "collect-logs", "completed"}
READ_ERRORS = (*INVALID, OSError, RecursionError, RuntimeError)
MAX_RECEIPT = 8 * 1024**2


def check_directory(path: Path) -> None:
    require(path.is_absolute() and not path.drive.startswith("\\") and ".." not in path.parts,
            "expected a local QA directory")
    for part in (*reversed(path.parents), path):
        info = part.lstat()
        require(stat.S_ISDIR(info.st_mode) and not getattr(info, "st_file_attributes", 0)
                & stat.FILE_ATTRIBUTE_REPARSE_POINT, "redirected QA directory")


def read_bytes(path: Path, report: dict) -> bytes:
    require(regular_file(path).st_size <= MAX_RECEIPT, "oversized receipt")
    with path.open("rb") as stream:
        data = stream.read(MAX_RECEIPT + 1)
    require(len(data) <= MAX_RECEIPT, "oversized receipt")
    report["sha256"][path.name] = sha256(data).hexdigest()
    return data


def finite(text: str) -> float:
    number = float(text)
    require(math.isfinite(number), "non-finite receipt number")
    return number


def read_receipt(path: Path, report: dict) -> dict:
    try:
        try:
            path.with_suffix(".partial").lstat()
            report["issues"].append(path.stem + ".partial")
        except FileNotFoundError:
            pass
        data = json.loads(read_bytes(path, report), object_pairs_hook=unique_object,
                          parse_float=finite, parse_constant=finite)
        require(isinstance(data, dict), "expected receipt object")
        return data
    except FileNotFoundError:
        report["issues"].append(path.name + ":missing")
    except READ_ERRORS:
        report["issues"].append(path.name + ":invalid")
    return {}


def check_frame(path: Path, mode: str, report: dict) -> None:
    try:
        if mode in DENIED:
            try:
                path.lstat()
            except FileNotFoundError:
                return
            raise ValueError("unexpected fixture for a deny control")
        data = read_bytes(path, report)
        with Image.open(BytesIO(data), formats=["PNG"]) as image:
            image.verify()
        with Image.open(BytesIO(data), formats=["PNG"]) as image:
            require(image.width * image.height <= 16_000_000 and image.mode == "RGB"
                    and not image.is_animated and fixture_pixels(image), "invalid fixture")
    except (*READ_ERRORS, SyntaxError, struct.error, zlib.error, Image.DecompressionBombError):
        report["issues"].append("window.png")


def digest(value) -> bool:
    return isinstance(value, str) and bool(re.fullmatch("[a-f0-9]{64}", value))


def check_sources(candidate: Path, run: dict, build_pin: str, controller_pin: str) -> None:
    require(digest(build_pin) and digest(controller_pin) and run["buildReceiptSha256"] == build_pin
            and run["controllerSha256"] == controller_pin and run["sourcesRechecked"] is True,
            "unverified source identity")
    build = recorded_build(candidate, build_pin)
    recorded = build["sources"]
    runner, verifiers = run["runner"], run["verifiers"]
    require(isinstance(runner, dict) and all(Path(name).suffix in RUNNER_TYPES for name in runner)
            and isinstance(verifiers, dict) and verifiers.keys() == set(VERIFIERS)
            and all(digest(value) for value in verifiers.values()), "unexpected source map")
    # Only the runner and the two external verifiers are recorded at run time.
    # Never fill in runner files with a newer checkout or the original build.
    current = {name: value for name, value in recorded.items() if Path(name).suffix not in RUNNER_TYPES}
    current.update(runner)
    validate_sources(current)
    changes = source_changes(recorded, current)
    require(not changes["build"] and run["sourceChanges"] == changes
            and controller_digest(build_pin, runner, verifiers) == controller_pin,
            "inconsistent source evidence")
    proof = build["signing"]
    require(re.fullmatch("[0-9A-F]{64}", proof["certificateSha256"])
            and proof["certificateSha256"] == run["platform"]["certificateSha256"]
            and proof["microsoftImage"] == VENDOR and isinstance(proof["qaImages"], list)
            and len(proof["qaImages"]) == len(QA_IMAGES) and set(proof["qaImages"]) == QA_IMAGES,
            "inconsistent recorded signing identity")


def check_package(package: dict, run: dict) -> None:
    require(package["platform"] == "windows-x86_64" and package["qaOnly"] is True
            and package["candidate"] == run["buildReceiptSha256"]
            and digest(run["archiveSha256"]) and package["archive"]["sha256"] == run["archiveSha256"]
            and type(package["archive"]["bytes"]) is int and package["archive"]["bytes"] > 0
            and package["phase"] == "finalized" and package["reopened"] is True
            and package["removed"] is True and package["cleaned"] is True
            and package["negativeControls"] == {"damagedImage": "80096010",
                                                 "differentIdentity": "Unexpected QA code-signing identity"},
            "incomplete or mismatched package receipt")


def check_platform(run: dict) -> None:
    platform = run["platform"]
    require(run["architecture"] == "AMD64" and isinstance(run["windows"], list)
            and len(run["windows"]) == 4 and all(isinstance(part, str) for part in run["windows"])
            and run["windows"][1] and re.fullmatch("[a-f0-9]{40}", run["commit"])
            and platform["initial"] == "untrusted" and platform["trusted"] is True
            and platform["restored"] is True, "incomplete platform receipt")


def flag(record: dict, key: str) -> bool | None:
    value = record.get(key) if isinstance(record, dict) else None
    return value if type(value) is bool else None


def diagnostic(text) -> str:
    # The original receipt remains available by hash. Do not echo paths,
    # switches, command lines, arbitrary JSON, or unbounded error strings.
    if isinstance(text, str) and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9 .:_-]{0,199}", text) and "--" not in text:
        return text
    return "<redacted>"


def network_events(record: dict, report: dict) -> None:
    """Preserve samples per service instance without inferring a missing marker."""
    timeline = record.get("jobTimeline")
    if not isinstance(timeline, dict) or not isinstance(timeline.get("processes"), list):
        return
    report["network"] = []
    for item in timeline["processes"][:128]:
        if not isinstance(item, dict) or item.get("service") != NETWORK:
            continue
        service = {}
        if unsigned(item.get("exitCode")):
            service["exitCode"] = item["exitCode"]
        samples = item.get("networkStartup")
        if isinstance(samples, list):
            service["samples"] = []
            for row in samples[:11]:
                if not isinstance(row, dict):
                    continue
                state = row.get("state")
                if state in ("sampled", "unavailable", "exited", "unsupported"):
                    event = {"state": state}
                    if state == "sampled":
                        for key in ("utilityMain", "childIo", "truncated"):
                            event[key] = flag(row, key)
                        if unsigned(row.get("unavailable")):
                            event["unavailable"] = row["unavailable"]
                    service["samples"].append(event)
        report["network"].append(service)


def failure_details(record: dict, report: dict) -> None:
    if "error" in record:
        report["error"] = diagnostic(record["error"])
    failures = record.get("failures")
    if isinstance(failures, list):
        report["failures"] = [diagnostic(item) for item in failures[:32]]
        if len(failures) > 32:
            report["issues"].append("truncatedFailures")
    if (not isinstance(failures, list) or not failures or failures[0] != record.get("error")
            or not all(isinstance(reason, str) and reason for reason in failures)):
        report["issues"].append("failureChain")
    snapshot = record.get("failureSnapshot")
    if isinstance(snapshot, dict) and "censusError" in snapshot:
        report["censusError"] = diagnostic(snapshot["censusError"])
    client = record.get("clientError")
    if isinstance(client, dict):
        report["clientError"] = {key: diagnostic(client[key]) for key in ("phase", "event", "name") if key in client}
        if type(client.get("code")) is int and -(2**31) <= client["code"] < 2**31:
            report["clientError"]["code"] = client["code"]
    for key in ("exitCode", "childExitCode", "hostError"):
        if unsigned(record.get(key)):
            report[key] = record[key]


def review_engine(path: Path, mode: str, run: dict, identities: set[str]) -> dict:
    report = {"directory": path.name, "mode": mode, "sha256": {}, "issues": [], "recordedPassed": None}
    issues = report["issues"]
    try:
        check_directory(path)
    except FileNotFoundError:
        issues.append("missingMode")
        return report
    except READ_ERRORS:
        issues.append("invalidModeDirectory")
        return report
    record = read_receipt(path / "engine.json", report)
    if not record:
        if not issues:
            issues.append("emptyEngine")
        return report
    report["recordedPassed"] = flag(record, "passed")
    if record.get("mode") != mode:
        issues.append("modeMismatch")
    if any(not digest(record.get(key)) or record[key] != run.get(key) for key in PINS):
        issues.append("engineIdentity")
    if isinstance(record.get("phase"), str) and record["phase"] in PHASES:
        report["phase"] = record["phase"]
    else:
        issues.append("missingOrUnknownPhase")
    events = record.get("events")
    if isinstance(events, list):
        observed = [item["event"] for item in events if isinstance(item, dict) and isinstance(item.get("event"), str)]
        report["refusedLaunches"] = [name for name in observed if name in REJECTED][:32]
        report["observed"] = [name for name in ("blank", "released", "visible", "closed", "shutdown", "normal-exit")
                              if name in observed]
    for key in ("remainingBeforeCleanup", "remainingAfterCleanup"):
        values = record.get(key)
        report[key] = len(values) if isinstance(values, list) and all(unsigned(pid) and pid for pid in values) else None
    report["containerRestored"] = flag(record.get("appContainerLifecycle"), "restored")
    network_events(record, report)
    if report["recordedPassed"] is not True or ERROR_FIELDS & record.keys():
        failure_details(record, report)
    if report["recordedPassed"] is True:
        # Each materialization has a random directory name. Chromium derives
        # the network container from that executable path. A copied archive
        # cannot supply an additional independent lifecycle measurement.
        sid = record.get("expectedNetworkSid")
        if isinstance(sid, str):
            if sid in identities:
                issues.append("reusedRuntimeIdentity")
            identities.add(sid)
        issues.extend(review_success(record))
        check_frame(path / "window.png", mode, report)
    elif report["recordedPassed"] is None:
        issues.append("missingOrInvalidResult")
    return report


def review(path: Path, build_pin: str = "", controller_pin: str = "") -> dict:
    """Inspect exactly one run. Never pool different candidates or attempts."""
    path = path.absolute()
    report = {"scope": "archive-only", "gateEvaluated": False, "status": "INCOMPLETE",
              "sha256": {}, "issues": [], "modes": []}
    issues = report["issues"]
    try:
        require(re.fullmatch("candidate-[0-9a-f]{16}", path.parent.name)
                and re.fullmatch("run-[0-9a-f]{16}", path.name), "invalid run directory")
        check_directory(path)
        report.update(candidate=path.parent.name, run=path.name)
        entries = {child.name for child in path.iterdir() if re.match(r"^[0-9]+-", child.name)}
    except READ_ERRORS:
        issues.append("invalidRunDirectory")
        return report

    run = read_receipt(path / "run.json", report)
    package = read_receipt(path / "package.json", report)
    report["recordedPassed"] = flag(run, "passed")
    report["package"] = {key: flag(package, key) for key in ("reopened", "removed", "cleaned")}
    report["platform"] = {key: flag(run.get("platform"), key) for key in ("trusted", "restored")}
    if report["recordedPassed"] is None:
        issues.append("missingOrInvalidResult")
    report["sourcesRechecked"] = flag(run, "sourcesRechecked")
    if report["sourcesRechecked"] is not True or not digest(run.get("controllerSha256")):
        issues.append("sourceReceiptIncomplete")
    if ERROR_FIELDS & run.keys():
        issues.append("runFailure")
    if not build_pin or not controller_pin:
        issues.append("independentPinsMissing")
    else:
        try:
            check_sources(path.parent, run, build_pin, controller_pin)
            report["sha256"]["build.json"] = build_pin
            report["controllerSha256"] = controller_pin
        except READ_ERRORS:
            issues.append("sourceIdentity")
    for name, check, args in (("package", check_package, (package, run)), ("platform", check_platform, (run,))):
        try:
            check(*args)
        except INVALID:
            issues.append(name)

    planned = {}
    try:
        modes = run["modes"]
        require(isinstance(modes, list) and all(isinstance(mode, str) for mode in modes), "invalid modes")
        validate_modes(modes)
        planned = {f"{i:02}-{mode}": mode for i, mode in enumerate(modes)}
    except INVALID:
        issues.append("invalidPlan")
    extra = entries - planned.keys()
    if extra:
        issues.append("unplannedDirectories")
    # Review readable siblings even when the plan or an earlier slot was
    # lost. Only known, locally constructed relative names can be opened.
    known = {f"{i:02}-{mode}": mode for i in range(10) for mode in MODES}
    slots = {**planned, **{name: known[name] for name in sorted(extra & known.keys())}}
    identities = set()
    for name, mode in slots.items():
        report["modes"].append(review_engine(path / name, mode, run, identities))
    if report["recordedPassed"] is False or any(item["recordedPassed"] is False for item in report["modes"]):
        report["status"] = "FAILED"
    elif not issues and all(not item["issues"] for item in report["modes"]):
        report["status"] = "CONSISTENT"
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--receipt-sha256", default="")
    parser.add_argument("--controller-sha256", default="")
    args = parser.parse_args()
    result = review(args.run, args.receipt_sha256, args.controller_sha256)
    print(json.dumps(result, sort_keys=True, indent=2))
    raise SystemExit(0 if result["status"] == "CONSISTENT" else 1)
