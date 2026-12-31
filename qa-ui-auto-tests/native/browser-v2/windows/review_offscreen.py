"""Match a single signed Windows OSR observation to the current checkout."""
from __future__ import annotations

import json
import re
import subprocess
import sys

from candidate import ROOT, WORK, distribution, require
from probe_modes import AC_OSR, OSR
from receipt_archive import read_receipt
from review_lifecycle import review
from source_evidence import compare_sources, recorded_build


def verify(pins: str, *, standard: bool = False) -> dict:
    mode = AC_OSR if standard else OSR
    # No arbitrary path, executable or URL is accepted from the fixture.
    require(re.fullmatch(r"[a-f0-9]{16},[a-f0-9]{16}(?:,[a-f0-9]{64}){5}", pins), "invalid OSR pins")
    candidate, run, build_pin, controller, run_pin, package_pin, engine_pin = pins.split(",")
    source = WORK / ("candidate-" + candidate)
    target = source / ("run-" + run)
    current = compare_sources(source, build_pin)
    current.require_pin(controller)
    report = review(target, build_pin, controller)
    require(report["status"] == "CONSISTENT" and len(report["modes"]) == 1
            and report["modes"][0]["mode"] == mode, "incomplete OSR observation")
    observed = report["sha256"]
    require(observed["run.json"] == run_pin and observed["package.json"] == package_pin
            and report["modes"][0]["sha256"]["engine.json"] == engine_pin, "wrong OSR receipt")
    latest = {"sha256": {}, "issues": []}
    run_record = read_receipt(target / "run.json", latest)
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    version = distribution(recorded_build(source, build_pin))
    require(latest["sha256"]["run.json"] == run_pin and run_record["commit"] == head
            and run_record["cef"] == version, "different Windows CEF source revision")
    current.recheck()
    return {"case": "TC-BV2-WIN-002" if standard else "TC-BV2-WIN-001",
            "commit": head, "cef": version, "scope": "offline-ac-osr" if standard else "offline-osr",
            "sha256": observed, "engine": report["modes"][0]["sha256"]}


def verify_routes(pins: str) -> dict:
    from probe_modes import ENGINE_DIRECT, ENGINE_RELAY

    pair = pins.split(";")
    require(len(pair) == 2, "expected two route records")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    digests, owners, archives = {}, set(), set()
    for mode, text in zip((ENGINE_DIRECT, ENGINE_RELAY), pair, strict=True):
        require(re.fullmatch(r"[a-f0-9]{16},[a-f0-9]{16}(?:,[a-f0-9]{64}){5}", text), "invalid route pins")
        candidate, run, build, controller, result, package, engine = text.split(",")
        owners.add((candidate, build, controller))
        source = WORK / ("candidate-" + candidate)
        target = source / ("run-" + run)
        current = compare_sources(source, build)
        current.require_pin(controller)
        report = review(target, build, controller)
        require(report["status"] == "CONSISTENT" and len(report["modes"]) == 1 and
                report["modes"][0]["mode"] == mode and report["sha256"]["run.json"] == result and
                report["sha256"]["package.json"] == package and
                report["modes"][0]["sha256"]["engine.json"] == engine, "incorrect engine route evidence")
        check = {"sha256": {}, "issues": []}
        final = read_receipt(target / "run.json", check)
        require(not check["issues"] and check["sha256"]["run.json"] == result and
                final["commit"] == head and final.get("compactRuntimeRemoved") is True,
                "outdated engine route or residual code")
        archives.add(final["archiveSha256"])
        digests[mode] = {"run": result, "package": package, "engine": engine}
        current.recheck()
    require(len(owners) == 1 and len(archives) == 2, "mismatched build or duplicate installation")
    return {"case": "TC-BV2-WIN-003", "scope": "signed-routes", "commit": head, "sha256": digests}


if __name__ == "__main__":
    require(sys.argv[1:] in ([], ["--standard-comparison"], ["--engine-routes"]), "unknown receipt type")
    if sys.argv[1:] == ["--engine-routes"]:
        print(json.dumps(verify_routes(sys.stdin.read(1024))))
    else:
        print(json.dumps(verify(sys.stdin.read(512), standard=bool(sys.argv[1:]))))
