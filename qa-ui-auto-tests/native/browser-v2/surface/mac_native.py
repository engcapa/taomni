"""Pair three serial TC-BV2-012 native cases with the Intel macOS controller.

Run from the checkout with the qa-ui-auto scripts on PYTHONPATH. The config
must select a current Release QA binary. The operator never prints the token
or gives a pairing file to the CEF process.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile

from blank_peer import require
from mac_workbench import digest, write
from qa_ui_auto.provenance import input_digest
from qa_ui_auto.runner_receipt import collect_report_artifacts, verify_runner_receipt

CASE = "TC-BV2-012"
HERE = Path(__file__).resolve().parent
REPO = HERE.parents[3]


def check_case(cold):
    run, = (cold / "native").glob("run-*")
    receipt = json.loads((run / "runner_receipt.json").read_bytes())
    require(verify_runner_receipt(receipt)["valid"] and receipt["purpose"] == "native-runner"
            and receipt["exitCode"] == 0 and receipt["artifacts"] == collect_report_artifacts(run),
            "invalid native receipt or changed artifacts")
    summary = json.loads((run / "summary.json").read_bytes())
    require(summary["mode"] == "native" and summary["platform"] == "Darwin"
            and summary["identity_stable"] is True and summary["dry_run"] is False
            and summary["selection"]["selected"] == [CASE] and summary["exit_code"] == 0
            and summary["totals"] == dict(total=1, passed=1, failed=0, skipped=0),
            "native selection or execution failed")
    identity = summary["native_identity"]
    case, = summary["cases"]
    source, = (REPO / "qa-ui-auto-tests/cases").glob(CASE + "-*.testcase.yaml")
    require(identity["identifier"] == "com.taomni.app.qa" and identity["profile"] == "release"
            and identity["source_sha256"] == summary["identity"]["source_sha256"]
            and identity["binary_sha256"] == digest(Path(identity["binary"]))
            and case["id"] == CASE and case["status"] == "passed"
            and case["case_sha256"] == input_digest(source), "wrong application or stale case")
    return dict(run=run.name, receipt=digest(run / "runner_receipt.json"),
                summary=digest(run / "summary.json"), case=case["case_sha256"],
                binary=identity["binary_sha256"], **summary["identity"])


def native(config, cold, port, token):
    require(port.isdecimal() and 1024 <= int(port) <= 65535, "invalid private port")
    with tempfile.TemporaryDirectory(prefix="taomni-pair-", dir="/private/tmp") as directory:
        pairing = Path(directory) / "code"
        require(not pairing.is_relative_to(cold.resolve()), "pairing in report")
        with pairing.open("x", encoding="ascii") as file:
            file.write(port + "." + token)
        subprocess.run([sys.executable, "-m", "qa_ui_auto", "run", "--mode", "native",
                        "--config", config, "--filter", CASE, "--require-pass",
                        "--report-dir", cold / "native", "--keep-runs", "0"],
                       env=dict(os.environ, TAOMNI_QA_CEF_SURFACE=str(pairing)),
                       check=True, timeout=240)


def drive(controller, config, out):
    observations = []
    token = None
    ready = False
    for line in controller.stdout:
        marker, _, arg = line.strip().partition(" ")
        index = len(observations) + 1
        cold = out / f"cold-{index}"
        if marker == "WORKBENCH-TOKEN":
            require(not ready and token is None and arg == str(index), "unexpected pairing order")
            token = secrets.token_hex(32)
            controller.stdin.write(token + "\n")
            controller.stdin.flush()
        elif marker == "WORKBENCH-PORT":
            require(token is not None and not ready, "unexpected port")
            native(config, cold, arg, token)
            token = None
            ready = True
        elif marker == "WORKBENCH-DONE":
            require(ready and arg == str(index), "wrong workbench index")
            engine = json.loads((cold / "engine.json").read_bytes())
            require(engine["passed"] is True and engine["index"] == index
                    and engine["releaseHeartbeats"] == 3 and engine["whitePixels"] == 400000
                    and engine["metrics"]["tabsOpened"] == 3 and engine["metrics"]["privateTabs"] == 1
                    and engine["metrics"]["acks"] == engine["metrics"]["frames"] > 0,
                    "incomplete interaction receipts")
            observations.append(dict(index=index, browserPid=engine["browserPid"],
                                     profile=engine["profileId"], tree=engine["treeSha256"],
                                     head=engine["head"], engine=digest(cold / "engine.json"),
                                     **check_case(cold)))
            ready = False
        else:
            print(line, end="", flush=True)
    require(controller.wait(timeout=10) == 0, "macOS controller failed")
    return observations


def main(build, config, out):
    require(sys.platform == "darwin" and not out.exists() and Path.cwd() == REPO,
            "expected a fresh report and the macOS checkout root")
    os.umask(0o077)
    command = [sys.executable, "-u", HERE / "mac_workbench.py", build, out, "--runs", "3"]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
        try:
            runs = drive(child, config, out)
        finally:
            child.stdin.close()
    record = json.loads((out / "build.json").read_bytes())
    if record.get("macosAngle", {}).get("status") == "unavailable":
        require(not runs and not record["cefLaunched"] and not record["passed"], "late ANGLE exemption")
        print("ANGLE unavailable", record["macosAngle"])
        return
    require(record["passed"] and len(runs) == 3
            and len({row["profile"] for row in runs}) == len({row["browserPid"] for row in runs}) == 3
            and {row["tree"] for row in runs} == {record["treeSha256"]}
            and {row["head"] for row in runs} == {record["head"]}
            and all(len({row[key] for row in runs}) == 1
                    for key in ("case", "binary", "runner_sha256", "source_sha256")),
            "cold runs are incomplete or use different inputs")
    write(out / "verified.json", dict(passed=True, case=CASE, runs=runs, build=digest(out / "build.json")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("config", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    main(args.build, args.config, args.out)
