"""Build and calibrate the read-only ETW observer on the QA runner."""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys

from runtime import digest, require

WINDOWS = Path(__file__).resolve().parent.parent / "windows"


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
    (output / "observer-calibration.json").write_text(json.dumps(record), encoding="utf-8")
