"""Reconcile one documented Windows CEF QA installation, copy or update attempt.

Read-only and independent of launch review. This cannot establish release
trust or recover deleted runtime bytes. Unknown attempts remain incomplete.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re

from candidate import require
from installation_checks import (
    BASE, NEXT, check_build, check_comment, check_control, check_faults, check_matrix_source,
    check_updates, fixture_markers, update_markers,
)
from installation_history import ATTEMPTS, BUILDS, SUPERVISED, Reference, expected_controls
from receipt_archive import READ_ERRORS, check_directory, check_package, digest, flag, read_bytes, read_receipt


def checked(report: dict, label: str, action, *args, **kwargs):
    """Never let an invalid observation swallow other readable evidence."""
    try:
        return action(*args, **kwargs)
    except READ_ERRORS:
        report["issues"].append(label)
        return None


def log_text(path: Path, report: dict) -> str:
    try:
        return read_bytes(path, report).decode("utf-8", errors="replace")
    except FileNotFoundError:
        report["issues"].append(path.name + ":missing")
    except READ_ERRORS:
        report["issues"].append(path.name + ":invalid")
    return ""


def verify_log(report: dict, name: str, text: str, fixture: str, expected: list[str] | None):
    markers = checked(report, name + ":fixture", fixture_markers, text, fixture)
    matched = bool(markers and expected and markers == expected)
    report["logs"][name] = {"fixtureComplete": markers is not None, "markersMatch": matched}
    if markers and not matched:
        report["issues"].append(name + ":markers")


def compare_pins(report: dict, reference: Reference, kind: str) -> None:
    for name, pin in reference.pins(kind).items():
        if pin is None:
            state = "notDocumented"
        elif name not in report["sha256"]:
            state = "missing"
        elif pin != report["sha256"][name]:
            state = "mismatch"
        else:
            state = "matched"
        report["documentPins"][name] = state
        if state != "matched":
            report["issues"].append(name + ":" + state + "Pin")


def package_identity(package: dict, candidate: str, archive: str, legacy: bool) -> None:
    check_package(package, {"buildReceiptSha256": candidate, "archiveSha256": archive}, legacy=legacy)
    if not legacy:
        require(re.fullmatch("TaomniCefQA-[a-f0-9]{32}", package["temporaryName"]), "missing install identity")


def base_metadata(package: dict) -> None:
    check_comment(package["signingPublicKey"], {**package["archive"], "sidecar": package["sidecar"]}, BASE)


def control_evidence(report: dict, kind: str, matrix: dict, expected: dict) -> None:
    results = {}
    controls = matrix.get("controls")
    if not isinstance(controls, dict):
        report["issues"].append("invalidControlTable")
        controls = {}
    extra = len(controls.keys() - expected.keys())
    if extra:
        report["issues"].append("unexpectedControls")
    for name, reason in expected.items():
        if name not in controls:
            outcome = "missing"
        elif checked(report, name + ":malformed", check_control, matrix, kind, name, reason):
            outcome = "recorded"
        else:
            outcome = "mismatch"
        if outcome != "recorded":
            report["issues"].append(name + ":" + outcome)
        results[name] = outcome
    report["controls"] = results
    report["recordedControlCount"] = sum(state == "recorded" for state in results.values())
    report["unexpectedControlCount"] = extra


def matrix_evidence(report: dict, reference: Reference, kind: str, matrix: dict,
                    package: dict, build: dict, runtime: int | None, archive: str) -> None:
    issues = report["issues"]
    expected = expected_controls(kind, reference.host_controls)
    report["recordedPassed"] = flag(matrix, "passed")
    report["recordedRecovery"] = flag(matrix, "recovered")
    if report["recordedPassed"] is not True or report["recordedRecovery"] is not True:
        issues.append("recoveryUnconfirmed")
    if matrix.get("buildReceiptSha256") != BUILDS[reference.candidate]:
        issues.append("wrongMatrixBuild")
    installed = package.get("archive")
    if not digest(archive) or not isinstance(installed, dict) or archive != installed.get("sha256"):
        issues.append("wrongMatrixArchive")
    report["sourceComparison"] = checked(report, "matrixSource", check_matrix_source, matrix, kind,
                                          reference.host_controls)
    control_evidence(report, kind, matrix, expected)
    report["limitations"].append("noPerRefusalTreeOrPointerHashes")
    if kind == "faults":
        report["limitations"].append("retryDestinationAndStagingCleanupNotIndependentlyRecorded")
        if runtime:
            report["expectedQuotaBytes"] = runtime - 1
            checked(report, "copyTargetOrBudget", check_faults, matrix, archive, runtime)
        return

    report["genericInstallerControls"] = ["missing", "linked", "digest"]
    report["qaFixtureControls"] = [name for name in expected if name not in report["genericInstallerControls"]]
    if reference.candidate == SUPERVISED and not reference.host_controls:
        report["notExercised"] = ["missing-host", "host-arm64"]
    metadata = matrix.get("archives")
    if isinstance(metadata, dict):
        for name in [*sorted(expected.keys() - {"space"}), "clean"]:
            checked(report, "metadata:" + name, check_comment, package.get("signingPublicKey"),
                    metadata.get(name), NEXT)
    else:
        issues.append("missingUpdateMetadata")
    if runtime:
        minimum = checked(report, "updateArchiveSetOrBudget", check_updates, matrix, build, runtime, expected)
        if minimum:
            report["expectedRequiredBytes"] = minimum
            report["expectedQuotaBytes"] = minimum - 1


def review(path: Path) -> dict:
    """Use documented, per-attempt inputs and only fixed artifact names."""
    report = {
        "scope": "historical-installation-only", "gateEvaluated": False, "status": "INCOMPLETE",
        "sha256": {}, "documentPins": {}, "logs": {}, "issues": [],
        "limitations": [
            "noRetainedZipForPayloadSignatureVerification",
            "noIndependentInstallOrUninstallLogPins",
            "removalMarkerIdentifiesVersionOnly",
            "noIndependentRecheckOfRemovedFilesOrDataSentinel",
        ],
    }
    path = path.absolute()
    reference = ATTEMPTS.get(path.name)
    if not reference or path.parent.name != reference.candidate:
        report["issues"].append("unknownAttempt")
        return report
    try:
        check_directory(path)
    except READ_ERRORS:
        report["issues"].append("invalidAttemptDirectory")
        return report
    kind = path.name.split("-", 1)[0]
    report.update(candidate=reference.candidate, attempt=path.name, kind=kind)
    if reference.interrupted:
        report["issues"].append("documentedInterruption")
    if reference.legacy_package:
        report["limitations"].append("legacyPackageHasNoPhaseOrTemporaryName")

    build = read_receipt(path.parent / "build.json", report)
    package = read_receipt(path / "package.json", report)
    matrix = read_receipt(path / (kind + ".json"), report) if kind != "install" else {}
    install = log_text(path / "install.log", report)
    uninstall = log_text(path / "uninstall.log", report)
    updates = log_text(path / "updates.log", report) if kind == "updates" else ""
    compare_pins(report, reference, kind)
    runtime = checked(report, "runtimeInventory", check_build, build, supervised=reference.candidate == SUPERVISED)
    if runtime is not None:
        report["runtimeBytes"] = runtime
    report["recordedPackage"] = {key: flag(package, key) for key in ("reopened", "removed", "cleaned")}
    if kind == "install":
        archive = checked(report, "baseArchive", lambda: package["archive"]["sha256"])
    else:
        archive = matrix.get("archiveSha256" if kind == "faults" else "baseArchiveSha256")
        checked(report, "matrixEvidence", matrix_evidence, report, reference, kind, matrix,
                package, build, runtime, archive)
    checked(report, "packageIdentity", package_identity, package, BUILDS[reference.candidate],
            archive, reference.legacy_package)
    checked(report, "metadata:base", base_metadata, package)
    verify_log(report, "install.log", install, "install_signed_candidate",
               ["TAOMNI_CEF_QA_ACTIVATED " + archive] if digest(archive) else None)
    verify_log(report, "uninstall.log", uninstall, "uninstall_signed_candidate",
               ["TAOMNI_CEF_QA_REMOVED " + BASE])
    if kind == "updates":
        markers = checked(report, "updateMarkers", update_markers, matrix,
                          expected_controls(kind, reference.host_controls))
        verify_log(report, "updates.log", updates, "updates::verify_signed_upgrades", markers)
    if report.get("recordedPassed") is False:
        report["status"] = "FAILED"
    elif not report["issues"]:
        report["status"] = "CONSISTENT"
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("attempt", type=Path)
    result = review(parser.parse_args().attempt)
    print(json.dumps(result, sort_keys=True, indent=2))
    raise SystemExit(0 if result["status"] == "CONSISTENT" else 1)
