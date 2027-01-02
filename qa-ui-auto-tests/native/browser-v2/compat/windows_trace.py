"""Build and calibrate the read-only ETW observer on the QA runner."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import sys

from runtime import digest, require

WINDOWS = Path(__file__).resolve().parent.parent / "windows"
BROKER_STAGES = ("requests decodedRequests knownPeers paths posted decodedPosts "
                 "kernelConnects kernelSends kernelPaths otherCaller sameTcb samePath "
                 "sameOwner sameConnection sameBytes sameTime sameThread linked duplicates stale overflow "
                 "postV0 postV1 postV2 postUnsupported postTcb noConnectionId outOfOrder postAfterSend lateSend").split()


def broker_control(binary, scratch):
    """Diagnose a WSADuplicateSocket handoff separately from the existing controls."""
    result = {"calibrated": False}
    try:
        probe = subprocess.run([binary, "--broker-control"], timeout=20, cwd=scratch, capture_output=True)
        result["code"] = probe.returncode
        lines = probe.stdout.decode("ascii").splitlines()
        fields, = [line[14:].split(" ") for line in lines if line.startswith("broker-stages ")]
        if len(fields) != len(BROKER_STAGES) or not all(
                re.fullmatch(r"0|[1-9][0-9]{0,19}", item) for item in fields):
            raise ValueError("Unexpected socket handoff counters")
        stages = dict(zip(BROKER_STAGES, map(int, fields)))
        expected = {key: 1 for key in BROKER_STAGES}
        expected.update(kernelPaths=2, duplicates=0, stale=0, overflow=0, postUnsupported=0,
                        postV0=0, postV1=0, postV2=0, noConnectionId=0, outOfOrder=0, postAfterSend=0, lateSend=0)
        matched = any(stages == {**expected, version: 1} for version in ("postV0", "postV1", "postV2"))
        result.update(stages=stages, calibrated=probe.returncode == 0 and matched)
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        result["gap"] = type(exc).__name__
    return result


def observer(scratch, output, env):
    require(os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
            and env["TAOMNI_QA_BROWSER_LAB"] == "disposable-runner"
            and not env.get("TAOMNI_QA_BROWSER_PUBLIC") and not env.get("TAOMNI_QA_BROWSER_DIAGNOSTIC"),
            "Use the separate controlled Windows group for ETW")
    binary = scratch / "bv2-endpoint-observer.exe"
    subprocess.run(["cl.exe", "/nologo", "/EHsc", "/std:c++20", "/O2", "/utf-8", "/guard:cf",
                    "/DTAO_COMPARISON_ETW", str(WINDOWS / "endpoint_trace.cc"), "/Fe" + str(binary),
                    "/link", "/Brepro", "/DYNAMICBASE", "/NXCOMPAT"], cwd=scratch, check=True)
    # Calibration involves a cache-only DNS query and loopback sockets.
    # Missing rights do not trigger elevation or prevent collecting other
    # evidence. The dependent cases still fail their observation gate.
    sys.path.insert(0, str(WINDOWS))
    from endpoint_receipt import counters
    record = {"sha256": digest(binary), "calibrated": False}
    try:
        probe = subprocess.run([binary], timeout=25, cwd=scratch, capture_output=True)
        record["code"] = probe.returncode
        if probe.returncode == 0:
            baseline = counters(probe.stdout.decode("ascii").splitlines())
            require(baseline["observedProcesses"] == 1 and baseline["outside"] == 0 and baseline["dns"]
                    and baseline["tcpPosted"] and baseline["connectedDatagrams"] and baseline["kernelNetwork"]
                    and baseline["kernelSends"] and baseline["kernelConnects"] and baseline["kernelDatagrams"] >= 2
                    and baseline["udpOwnerMatched"] >= 2 and baseline["routeClosedQuiet"] == 1
                    and baseline["routeClosedSent"] == 1 and not baseline["routePending"]
                    and not baseline["udpOwnerConflict"], "Uncalibrated Windows counters")
            record.update(calibrated=True, calibration=baseline)
            env.update(TAOMNI_QA_BROWSER_ETW=str(binary), TAOMNI_QA_BROWSER_ETW_SHA256=record["sha256"])
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        record["gap"] = type(exc).__name__
    record["brokerControl"] = broker_control(binary, scratch)
    (output / "observer-calibration.json").write_text(json.dumps(record), encoding="utf-8")
