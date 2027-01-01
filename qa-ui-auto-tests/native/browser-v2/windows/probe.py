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

from candidate import ROOT, VERSION, WORK, distribution, require
from probe_modes import ENGINE_MODES, INSTALL_MODES, ISOLATED, MODES, STANDARD_SIGNED, WORKBENCH_MODES, validate_modes
from package_qa import Package, guarded_cleanup, installed, verify_active
from runtime_tree import materialize, retire_compact, verify_for_launch
from source_evidence import compare_sources


@contextmanager
def platform_trust(package: Package, runtimes: list[Path], record: dict):
    modes = record.get("modes", [])
    compare_install = not INSTALL_MODES.isdisjoint(modes)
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
        scope = "-INSTALL" if compare_install else ""
        if modes and modes[0] in ISOLATED:
            scope = "-" + modes[0].upper()
        print("CHECK" + scope + "-TRUST", pin, flush=True)
        prefix = "READY" + scope + " "
        require(input() == prefix + pin, "missing authorization for this exact QA leaf and scope")
        for runtime in runtimes:
            verify_for_launch(package, runtime)
        observation["trusted"] = True
        yield


def workbench_pairing():
    import sys
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "surface"))
    try:
        from bridge import paired
    finally:
        sys.path.pop(0)
    print("PAIR-WORKBENCH", flush=True)
    return paired("win32", input())


def run(source: Path, expected: str, modes: list[str], *, controller_sha256: str) -> Path:
    require(source.parent == WORK and source.name.startswith("candidate-"), "unexpected QA source")
    validate_modes(modes)
    sources = compare_sources(source, expected)
    sources.require_pin(controller_sha256)
    output = source / ("run-" + secrets.token_hex(8))
    output.mkdir()
    print("Output", output, flush=True)
    receipt = {
        "windows": platform.win32_ver(), "architecture": platform.machine(),
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        **sources.report(), "sourcesRechecked": False,
        "modes": modes, "passed": False,
    }

    def recheck():
        sources.recheck()
        receipt["sourcesRechecked"] = True

    try:
        with guarded_cleanup("run and source recheck failed", recheck), \
                installed(source, expected, output) as package:
            from engine import run_engine
            receipt["archiveSha256"] = package.digest
            receipt["cef"] = distribution(package.proof)
            require(STANDARD_SIGNED.isdisjoint(modes) or receipt["cef"] == VERSION,
                    "standard AppContainer comparisons require CEF 158")
            runtimes = [materialize(package, compact=mode in ENGINE_MODES) for mode in modes]
            sources.recheck()

            def retire():
                if modes[0] in ENGINE_MODES:
                    retire_compact(package, runtimes[0])
                    receipt["compactRuntimeRemoved"] = True

            with guarded_cleanup("execution tree cleanup failed", retire), platform_trust(package, runtimes, receipt):
                for index, (mode, runtime) in enumerate(zip(modes, runtimes, strict=True)):
                    print("Running", mode, flush=True)
                    sources.recheck()
                    target = output / f"{index:02}-{mode}"
                    if mode in WORKBENCH_MODES:
                        run_engine(package, runtime, target, mode, sources=sources, pairing=workbench_pairing)
                    else:
                        run_engine(package, runtime, target, mode, sources=sources)
        receipt["passed"] = True
    finally:
        (output / "run.json").write_text(json.dumps(receipt, sort_keys=True, indent=2), "utf-8")
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    parser.add_argument("modes", nargs="+", choices=MODES)
    parser.add_argument("--controller-sha256", required=True,
                        help="Pin the reviewed source_evidence.py controller digest for this build")
    parser.add_argument("--external-trust", action="store_true", required=True,
                        help="Require an independently authorized, isolated trust controller on stdin")
    args = parser.parse_args()
    run(args.candidate.resolve(strict=True), args.receipt_sha256, args.modes,
        controller_sha256=args.controller_sha256)
