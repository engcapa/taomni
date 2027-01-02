"""Short Windows checks. No browser profile, SDK, desktop install, or signing input."""
from __future__ import annotations

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

from runtime import HERE, ROOT, require


def transport(directory: Path):
    """Compile the production transport and run all the Windows pipe cases."""
    source = HERE.parent / "transport"
    binary = directory / "pipe-test.exe"
    subprocess.run([
        "cl.exe", "/nologo", "/EHsc", "/std:c++20", "/O2", "/utf-8", "/guard:cf",
        "/DNOMINMAX", "/DUNICODE", "/D_UNICODE", "/I" + str(ROOT / "src-tauri/plugins/tao-browser/native"),
        source / "pipe_test.cc", ROOT / "src-tauri/plugins/tao-browser/native/transport.cc",
        "/Fe" + str(binary), "/link", "/DYNAMICBASE", "/NXCOMPAT",
    ], cwd=directory, timeout=90, check=True)
    result = subprocess.run([sys.executable, "-B", source / "pipe_test.py", binary, "-v"], cwd=directory,
                            capture_output=True, text=True, timeout=65)
    text = result.stdout + result.stderr
    require(result.returncode == 0 and re.search(r"^test_duplex_reads_progress_during_a_blocked_frame .* \.\.\. ok$",
                                                text, re.M)
            and text.rstrip().endswith("\nOK"), "Windows pipe checks did not complete without skips")


def broker_tests(directory: Path):
    binary = directory / "broker-test.exe"
    subprocess.run([
        "cl.exe", "/nologo", "/EHsc", "/std:c++20", "/O2", "/utf-8", "/UNDEBUG", "/guard:cf",
        HERE.parent / "windows/endpoint_broker_test.cc", "/Fe" + str(binary),
        "/link", "/DYNAMICBASE", "/NXCOMPAT",
    ], cwd=directory, timeout=90, check=True)
    subprocess.run([binary], cwd=directory, timeout=15, check=True)


def authorized(env, head):
    return (env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("GITHUB_EVENT_NAME") == "workflow_dispatch"
            and env.get("QA_GROUP") == "windows-contracts" and env.get("RUNNER_OS") == "Windows"
            and env.get("RUNNER_ARCH") == "X64" and env.get("GITHUB_SHA") == head
            and bool(re.fullmatch("[0-9a-f]{40}", head))
            and all(re.fullmatch("[1-9][0-9]*", env.get(k, "")) for k in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"))
            and not any(v for k, v in env.items() if k.upper().startswith(
                ("TAOMNI_", "QA_BROWSER_RELEASE_", "QA_NATIVE_ARTIFACT"))))


def main():
    import windows_trace
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    require(sys.platform == "win32" and platform.machine().lower() == "amd64" and authorized(os.environ, head),
            "Expected one explicitly selected, clean hosted Windows contract runner")
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    output = temp / "browser-windows-contracts"
    output.mkdir(exist_ok=False)
    with tempfile.TemporaryDirectory(dir=temp) as folder:
        work = Path(folder)
        transport(work)
        print("Windows pipe framing, duplex backpressure, cancellation, disconnect and timeout passed", flush=True)
        broker_tests(work)
        # Only the observer under test receives lab scope. No certificate,
        # profile, alias, system proxy or elevation is needed for self-test.
        env = {"TAOMNI_QA_BROWSER_LAB": "disposable-runner"}
        windows_trace.observer(work, output, env)
        proof = json.loads((output / "observer-calibration.json").read_bytes())
        require(proof["calibrated"] is True and proof["code"] == 0
                and proof["sha256"] == env["TAOMNI_QA_BROWSER_ETW_SHA256"],
                "Missing or incomplete Windows ETW calibration")
    (output / "checks.json").write_text(json.dumps({
        "source": head, "run": os.environ["GITHUB_RUN_ID"], "attempt": os.environ["GITHUB_RUN_ATTEMPT"],
        "duplex": True, "brokerTests": True, "observer": proof["sha256"], "browserLaunched": False,
        "brokerCalibrated": proof["brokerControl"]["calibrated"] is True,
    }), encoding="ascii")
    require(proof["brokerControl"]["calibrated"] is True,
            "Socket handoff calibration incomplete. See observer-calibration.json")


if __name__ == "__main__":
    main()
