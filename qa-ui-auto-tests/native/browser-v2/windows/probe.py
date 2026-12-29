"""Exercise a Windows CEF installation with independently managed platform trust.

Never modifies certificate stores. This runner requires a separate, authorized
test environment operator to signal both transitions over stdin. Both signals
are checked against the actual platform verification result.
"""
import argparse
from contextlib import contextmanager
import json
import platform
from pathlib import Path
import secrets
import subprocess

from candidate import ROOT, WORK, file_digest, require
from probe_modes import INSTALL_WINDOW, MODES
from package_qa import Package, guarded_cleanup, installed, verify_active
from runtime_tree import materialize, verify_for_launch


@contextmanager
def platform_trust(package: Package, runtimes: list[Path], record: dict):
    compare_install = record.get("modes") == [INSTALL_WINDOW]
    require(not compare_install or len(runtimes) == 1, "expected a single installation copy")
    pin = package.proof["signing"]["certificateSha256"]
    record["platform"] = {"certificateSha256": pin, "initial": "untrusted",
                          "trusted": False, "restored": False}
    observation = record["platform"]

    def restore():
        print("CHECK-RESTORATION", pin, flush=True)
        # The operator must restore the test environment even after a failure
        # or a partially completed transition. An EOF cannot prove restoration.
        response = input()
        verify_active(package)
        require(response == "RESTORED " + pin, "expected independent restoration receipt")
        observation["restored"] = True

    with guarded_cleanup("test and platform restoration failed", restore):
        print("CHECK-INSTALL-TRUST" if compare_install else "CHECK-TRUST", pin, flush=True)
        prefix = "READY-INSTALL " if compare_install else "READY "
        require(input() == prefix + pin, "missing authorization for this exact QA leaf and scope")
        for runtime in runtimes:
            verify_for_launch(package, runtime)
        observation["trusted"] = True
        yield


def run(source: Path, expected: str, modes: list[str]) -> Path:
    require(source.parent == WORK and source.name.startswith("candidate-"), "unexpected QA source")
    require(0 < len(modes) <= 10 and set(modes) <= set(MODES), "invalid modes")
    require(INSTALL_WINDOW not in modes or modes == [INSTALL_WINDOW],
            "the installation comparison requires a single installation copy")
    require("registered-deny" not in modes or modes == ["registered-deny"],
            "the pre-registered control requires a separate deny-only run")
    output = source / ("run-" + secrets.token_hex(8))
    output.mkdir()
    print("Output", output, flush=True)
    receipt = {
        "windows": platform.win32_ver(), "architecture": platform.machine(),
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "buildReceiptSha256": expected,
        "runner": {path.name: file_digest(path)
                   for path in Path(__file__).resolve().parent.iterdir()
                   if path.is_file() and path.suffix in {".py", ".ps1", ".cs"}},
        "modes": modes, "passed": False,
    }
    try:
        with installed(source, expected, output) as package:
            from engine import run_engine
            receipt["archiveSha256"] = package.digest
            runtimes = [materialize(package) for _ in modes]
            with platform_trust(package, runtimes, receipt):
                for index, (mode, runtime) in enumerate(zip(modes, runtimes, strict=True)):
                    print("Running", mode, flush=True)
                    run_engine(package, runtime, output / f"{index:02}-{mode}", mode)
        receipt["passed"] = True
    finally:
        (output / "run.json").write_text(json.dumps(receipt, sort_keys=True, indent=2), "utf-8")
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    parser.add_argument("modes", nargs="+", choices=MODES)
    parser.add_argument("--external-trust", action="store_true", required=True,
                        help="Require an independently authorized, isolated trust controller on stdin")
    args = parser.parse_args()
    run(args.candidate.resolve(strict=True), args.receipt_sha256, args.modes)
