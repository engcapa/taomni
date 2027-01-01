"""Signed Linux CEF QA controls. Run from a dedicated, disposable development checkout."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform

from build_candidate import HERE, summary
from control_scenarios import actions
from distribution import regular, require
import installer_binary
import installer_inputs
import launch_scope
from runtime_image import check_root
from runtime_tree import materialized, refusal_matrix
from signed_package import ROOT, check_install, installer, signed_run


def source_digests() -> dict:
    return installer_inputs.capture(ROOT, HERE)


def now() -> str:
    return datetime.now(timezone.utc).isoformat()


def run(cache: Path, output: Path, *, matrix: bool, x11: bool, loss: bool = False,
        nested: bool = False, gpu_order: bool = False, display_blank: bool = False) -> None:
    comparison = gpu_order or display_blank
    require(type(gpu_order) is bool and type(display_blank) is bool and not (gpu_order and display_blank)
            and (not comparison or not (x11 or matrix or loss or nested)), "use a separate GPU order report")
    require(not (loss or nested) or x11, "loss and nested controls also require --x11")
    output = output.absolute()
    require(output.resolve() == output and not os.path.lexists(output), "use a fresh report")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    report = {
        "schema": "linux-cef-qa-v2", "started": now(), "kernel": platform.release(),
        "platform": platform.machine(), "glibc": os.confstr("CS_GNU_LIBC_VERSION"),
        "stage": "package", "sources": source_digests(), "sandboxGatePassed": False,
        "requested": {"matrix": matrix, "x11": x11, "loss": loss, "nested": nested},
        "python": platform.python_version(),
        "installationPassed": False, "cleanup": False,
    }
    if display_blank:
        report.update(schema="linux-cef-qa-display-blank-v1", displayBlankControl=True)
    elif gpu_order:
        report.update(schema="linux-cef-qa-gpu-order-blank-v1", gpuOrderControl=True)
    root = None
    try:
        if x11 or comparison:
            from offline import check_harness, check_nested, run_control, run_loss
            report["launchScopeControl"] = launch_scope.run()
            report["loopbackControl"] = check_harness()
            if nested or comparison:
                check_nested()
        report["stage"] = "compile"
        print("Checking the Rust installer and exact Linux test entries", flush=True)
        runner, report["installer"] = installer_binary.build(ROOT / "src-tauri", output)
        require(source_digests() == report["sources"], "runner changed during compilation")
        report["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, report["sources"])
        report["stage"] = "package"
        print("Preparing both offline archives", flush=True)
        with signed_run(cache) as package:
            root = package.root
            report.update(candidate=summary(package.candidate), base=package.base, update=package.update,
                          qaPublicKeySha256=hashlib.sha256(package.public.encode()).hexdigest())
            report["stage"] = "install"
            print("Verifying empty-profile installation", flush=True)
            report["install"] = installer(package, output, "install", runner)
            try:
                pointer = check_install(package, updated=False)
                report["stage"] = "materialize"
                print("Materializing verified runtime", flush=True)
                with materialized(package, updated=False) as runtime:
                    if matrix:
                        report["stage"] = "faults"
                        report["materialization"] = refusal_matrix(package, runtime)
                        print("Refusal matrix complete", flush=True)
                    if comparison:
                        # Diagnostic bundle with its own schema. A crash or a
                        # clean blank cannot supply the normal engine evidence.
                        report["stage"] = "display-blank" if display_blank else "gpu-order-blank"
                        veto = "blank-only-display" if display_blank else "blank-only-gpu-order"
                        report["blankOnly"] = []
                        from weston_build import optional_tools
                        with optional_tools() as tools:
                            report["westonTools"] = tools.checked() if tools else None
                            for mode in ("Xvfb", "xwayland", "wayland"):
                                print("Observing", report["stage"], mode, flush=True)
                                row = run_control(package, runtime, output, "direct", mode,
                                                  tools=tools if mode == "wayland" else None,
                                                  gpu_order=gpu_order, display_blank=display_blank)
                                require(veto in row["blockers"] and row["fixtureReleased"] is False,
                                        "invalid comparison")
                                report["blankOnly"].append(row)
                    if x11:
                        report["stage"] = "standalone"
                        report["controls"] = []
                        for topology in ("host", "direct"):
                            print("Testing isolated X11 topology", topology, flush=True)
                            result = run_control(package, runtime, output, topology)
                            report["controls"].append(result)
                            print("Events", result["events"], "blockers", result["blockers"], flush=True)
                        if nested:
                            report["stage"] = "compositors"
                            report["compositors"] = []
                            from weston_build import optional_tools
                            with optional_tools() as tools:
                                report["westonTools"] = tools.checked() if tools else None
                                for mode in ("xwayland", "wayland"):
                                    for layout in ("host", "direct"):
                                        print("Checking isolated compositor", mode, layout, flush=True)
                                        row = run_control(package, runtime, output, layout, mode, tools=tools if mode == "wayland" else None)
                                        report["compositors"].append(row)
                                        print("Events", row["events"], "blockers", row["blockers"], flush=True)
                            report["compositorsPassed"] = all(
                                not item["blockers"] for item in report["compositors"])
                        if loss:
                            report["stage"] = "owner-and-entry-loss"
                            report["loss"] = []
                            for layout in ("host", "direct"):
                                for action in actions(layout):
                                    print("Checking supervision", layout, action, flush=True)
                                    report["loss"].append(run_loss(package, runtime, output, layout, action))
                            report["lossPassed"] = all(row["passed"] for row in report["loss"])
                require(check_install(package, updated=False) == pointer, "original changed")
                report["stage"] = "update"
                print("Exercising signed update and rollback", flush=True)
                report["upgrade"] = installer(package, output, "update", runner)
                report["stage"] = "reopen"
                with materialized(package, updated=True) as restored:
                    report["restored"] = restored.name == runtime.name
                    require(report["restored"], "the version did not roll back")
                report["stage"] = "uninstall"
            finally:
                print("Verifying uninstall and retention", flush=True)
                report["uninstall"] = installer(package, output, "remove", runner)
                sentinel = package.module / "data/sentinel"
                require(regular(sentinel).st_size == 4 and sentinel.read_bytes() == b"keep"
                        and not any(os.path.lexists(package.module / path)
                                    for path in ("versions", "runtime")), "incomplete uninstall")
        require(source_digests() == report["sources"], "runner changed")
        report["installationPassed"] = True
        if x11:
            report["standalonePassed"] = len(report["controls"]) == 2 and all(
                not item["blockers"] for item in report["controls"]
            )
        report["stage"] = "complete"
    finally:
        report["finished"] = now()
        report["cleanup"] = root is not None and not os.path.lexists(root)
        with (output / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, sort_keys=True)
    require(report["cleanup"], "temporary root not removed")
    print("Isolated installation checks complete", flush=True)
    if loss:
        require(report["lossPassed"], "supervision is BLOCKED")
    if x11:
        require(report["standalonePassed"], "X11 standalone control is BLOCKED")
    if nested:
        require(report["compositorsPassed"], "nested display controls are BLOCKED")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--matrix", action="store_true")
    parser.add_argument("--x11", action="store_true", help="run both standalone controls under xvfb-run")
    parser.add_argument("--loss", action="store_true", help="check loss, stalls and repeated closes")
    parser.add_argument("--nested", action="store_true", help="also try XWayland and Wayland-only")
    parser.add_argument("--gpu-order-blank", action="store_true",
                        help="separate, non-admitting direct GPU startup comparison under xvfb-run")
    parser.add_argument("--display-blank", action="store_true",
                        help="separate, non-admitting display comparison without a GL context under xvfb-run")
    options = parser.parse_args()
    run(options.cache, options.output, matrix=options.matrix, x11=options.x11,
        loss=options.loss, nested=options.nested, gpu_order=options.gpu_order_blank,
        display_blank=options.display_blank)
