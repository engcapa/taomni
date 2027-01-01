"""Supervise one hosted QA job; preserve runner results and clean owned processes."""
from __future__ import annotations

import argparse
from contextlib import ExitStack
import json
import os
import platform
from pathlib import Path
import signal
import shutil
import subprocess
import sys
import time
import urllib.request
from typing import TYPE_CHECKING

import yaml

from qa_ui_auto.console_process import console_kwargs
from qa_ui_auto.ci import selection_digest, selection_entry, write_json
from qa_ui_auto.ci_sharding import execution_workers

if TYPE_CHECKING:
    from ci_desktop import Desktop


def _prepare_runtime(stack: ExitStack, entry: dict, report: Path, config: dict) -> Desktop | None:
    """Own the desktop before services that observe or forward its X display.

    VNC and Wayland create DISPLAY inside Desktop, whereas Xvfb wrappers
    already supply it. Services must also close before that desktop exits.
    """
    desktop = None
    if entry["mode"] == "native":
        from ci_desktop import Desktop
        from qa_ui_auto.linux_profiles import DEFAULT_LINUX_PROFILE
        desktop = stack.enter_context(Desktop(report / "desktop", entry["capabilities"],
                                              entry.get("linux_profile") or DEFAULT_LINUX_PROFILE))
    if set(entry["capabilities"]) & {"ssh", "ssh_posix", "ssh_features", "clickhouse", "mysql", "vnc", "ard"}:
        from ci_services import Services
        stack.enter_context(Services(report / "services", entry["capabilities"], config))
    return desktop


def _runner_report_complete(report: Path) -> tuple[bool, str | None]:
    """Return whether the runner produced a trustworthy report.

    The hosted workflow is report-oriented: a completed suite may contain case
    failures, but a missing/unstable summary is an execution failure. Keep this
    distinction at the supervisor boundary so case failures do not masquerade
    as infrastructure errors in the aggregate report.
    """
    summaries = sorted(report.glob("run-*/summary.json"))
    if not summaries:
        return False, "runner did not produce summary.json"
    if len(summaries) > 1:
        return False, f"runner produced multiple summaries ({len(summaries)})"
    try:
        summary = json.loads(summaries[0].read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        return False, f"runner summary is unreadable: {exc}"
    if summary.get("dry_run") is not False:
        return False, "runner summary is not an execution report"
    if not summary.get("identity_stable"):
        return False, "runner report identity is unstable"
    if not isinstance(summary.get("cases"), list) or not isinstance(summary.get("totals"), dict):
        return False, "runner summary is missing case results"
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        # Publish in the owning job. The final verifier still downloads every
        # raw receipt, without a second long-lived runner copying full archives.
        from ci_live_shards import publish_progress
        publish_progress(report, summary, Path(os.environ["GITHUB_STEP_SUMMARY"]))
    return True, None


def _classify_runner_result(report: Path, runner_exit_code: int) -> dict:
    complete, report_error = _runner_report_complete(report)
    result = {"runner_exit_code": runner_exit_code}
    if complete and runner_exit_code not in (0, 1):
        complete = False
        report_error = f"abnormal runner exit after writing the report: {runner_exit_code}"
    if complete:
        # Case failures/skips are expected report content. Preserve the raw
        # runner status while making the supervisor status about completion.
        result["exit_code"] = 0
        if runner_exit_code:
            result["case_result_exit_code"] = runner_exit_code
    else:
        result["exit_code"] = 1
        result["error"] = report_error or f"runner exited with code {runner_exit_code}"
    return result


def native_webdriver_config(entry: dict, system: str, native_driver: str = "") -> dict:
    """Record the platform-specific native WebDriver launcher for this shard.

    macOS runs the QA app's own bridge: it binds from the first page-load
    callback, so a contended hosted runner can bind later than the 20 s default
    and fail every case of the shard at setup. The hosted config therefore
    always states a startup budget. Windows wraps msedgedriver so its own
    transport log is retained beside the report; Linux keeps the defaults.
    """
    if entry.get("mode") != "native":
        return {}
    if system == "Windows":
        return {"native_driver": native_driver}
    if system == "Darwin":
        return {"startup_timeout": 60}
    return {}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--selection", type=Path, required=True)
    parser.add_argument("--entry", required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    args.report.mkdir(parents=True, exist_ok=True)
    outcome = {"head": None, "entry": args.entry, "exit_code": 2, "stage": "selection"}
    write_json(args.report / "ci-outcome.json", outcome)
    scripts = Path(__file__).resolve().parent

    def stop(process):
        if process.poll() is not None:
            return
        if sys.platform == "win32":
            subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"], capture_output=True, **console_kwargs())
        else:
            os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            if sys.platform != "win32":
                os.killpg(process.pid, signal.SIGKILL)
            else:
                process.kill()
            process.wait()

    def launch(stack, command, **kwargs):
        process = subprocess.Popen(command, start_new_session=sys.platform != "win32", **kwargs, **console_kwargs())
        stack.callback(stop, process)
        return process

    def cancelled(signum, frame):
        raise RuntimeError(f"job cancelled (signal {signum})")

    signal.signal(signal.SIGTERM, cancelled)
    signal.signal(signal.SIGINT, cancelled)
    try:
        manifest, entry = selection_entry(args.selection, args.entry)
        outcome.update(head=manifest["head"], stage="prepare", selection_sha256=selection_digest(manifest),
                       run_id=os.environ.get("GITHUB_RUN_ID"), attempt=os.environ.get("GITHUB_RUN_ATTEMPT"))
        architecture = {"amd64": "X64", "x86_64": "X64", "arm64": "ARM64", "aarch64": "ARM64"}.get(platform.machine().lower())
        if architecture != entry["arch"]:
            raise RuntimeError(f"runner architecture {platform.machine()} differs from selected {entry['arch']}")
        write_json(args.report / "environment.json", {"platform": platform.system(), "architecture": architecture,
                   "python": platform.python_version(), "head": manifest["head"], "capabilities": entry["capabilities"],
                   "linux_profile": entry.get("linux_profile", ""), "desktop": entry.get("desktop", {})})
        with ExitStack() as stack:
            consent = None
            if entry["mode"] == "native" and platform.system() == "Darwin" and os.environ.get("GITHUB_ACTIONS") == "true":
                log = stack.enter_context((args.report / "macos-fixture-consent.log").open("w", encoding="utf-8"))
                consent = launch(stack, ["osascript", "-l", "JavaScript", str(scripts / "ci_macos_consent.js")],
                                 stdout=log, stderr=subprocess.STDOUT)
            config = {"app": {"base_url": "http://127.0.0.1:5000", "mode": entry["mode"]},
                      "worker": {"parallel": execution_workers(entry)},
                      "report": {"dir": str(args.report), "keep_runs": 0}}
            if installation := manifest.get("module_profile"):
                config["module_profile"] = installation
            if entry["mode"] == "native" and manifest.get("modular_rdp_p95") is True:
                config["rdp"] = {"modular_p95": True}
            if entry["mode"] == "native" and os.environ.get("QA_WORKSPACE_STAGE_TRACE") == "1":
                # Bind diagnostic instrumentation to the conditions digest.
                config["diagnostics"] = {"workspace_stage_trace": True}
            desktop = _prepare_runtime(stack, entry, args.report, config)
            if "java" in entry["capabilities"]:
                from ci_toolchains import prepare_java
                prepare_java(args.report / "java", entry["capabilities"])
                # Hosted images also contain newer JDKs. The app's automatic
                # discovery chooses the highest major (currently JDK 26 on
                # macOS), outside the pinned JDTLS compatibility range.
                config["app"]["tooling_java_home"] = os.environ["JAVA_HOME"]
                if "java25" in entry["capabilities"]:
                    config["app"]["tooling_java25_home"] = os.environ["JAVA25_HOME"]
            if "java-real-project" in entry["capabilities"]:
                from ci_java_project import prepare as prepare_java_project
                prepare_java_project(args.report / "java-real-project")
            if entry["mode"] == "native" and platform.system() == "Darwin" and os.environ.get("TAOMNI_QA_MACOS_LLDB") == "1":
                # Opt-in crash capture is part of the recorded run config.
                config["app"]["macos_lldb"] = True
            release = entry["mode"] == "native" and "release" in entry["capabilities"]
            if release:
                from native_build import qa_binary as release_binary
                config["app"]["native_binary"] = str(release_binary(release=True))
            if entry["mode"] == "native" and platform.system() == "Windows":
                driver = shutil.which("msedgedriver.exe")
                if not driver:
                    raise RuntimeError("WebView2 driver not found")
                wrapper = args.report.resolve() / "webview-driver.cmd"
                log_path = args.report.resolve() / "webview-driver.log"
                wrapper.write_text(f'@echo off\n"{driver}" --verbose "--log-path={log_path}" %*\n', encoding="utf-8")
                config["webdriver"] = native_webdriver_config(entry, platform.system(), str(wrapper))
            elif entry["mode"] == "native":
                webdriver = native_webdriver_config(entry, platform.system())
                if webdriver:
                    config["webdriver"] = webdriver
            cfg_path = args.report / "config.yaml"
            cfg_path.write_text(yaml.safe_dump(config, sort_keys=False), encoding="utf-8")
            if entry["mode"] == "native":
                outcome["stage"] = "build"
                write_json(args.report / "ci-outcome.json", outcome)
                build_log = stack.enter_context((args.report / "build.log").open("w", encoding="utf-8"))
                if os.environ.get("QA_NATIVE_ARTIFACT"):
                    from ci_native_artifact import install
                    install(Path(os.environ["QA_NATIVE_ARTIFACT"]), manifest, entry)
                    build_log.write("Verified shared native build artifact; no compilation in this shard.\n")
                else:
                    build = launch(stack, [sys.executable, str(scripts / "native_build.py"),
                                           *(["--release"] if release else [])],
                                   stdout=build_log, stderr=subprocess.STDOUT)
                    if build.wait():
                        raise RuntimeError("native build failed; see build.log")
                from native_build import identity_path, qa_binary
                binary = qa_binary(release=release)
                (args.report / "build-identity.json").write_bytes(identity_path(binary).read_bytes())
                outcome["stage"] = "portal-application"
                write_json(args.report / "ci-outcome.json", outcome)
                desktop.verify_application()
                if entry.get("desktop"):
                    config["desktop"] = desktop.facts
                    cfg_path.write_text(yaml.safe_dump(config, sort_keys=False), encoding="utf-8")
                if platform.system() == "Windows":
                    outcome["stage"] = "native-startup"
                    from qa_ui_auto.native_diagnostics import windows_startup_probe
                    windows_startup_probe(binary, args.report)
            else:
                log = stack.enter_context((args.report / "vite.log").open("w", encoding="utf-8"))
                pnpm = shutil.which("pnpm")
                if not pnpm:
                    raise RuntimeError("pnpm not found")
                process = launch(stack, [pnpm, "dev", "--host", "127.0.0.1", "--strictPort"],
                                           stdout=log, stderr=subprocess.STDOUT,
                                           env={**os.environ, "DEV_PROXY_ALLOW_PRIVATE": "1"})
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                for _ in range(90):
                    if process.poll() is not None:
                        raise RuntimeError("Vite exited; see vite.log")
                    try:
                        with opener.open(config["app"]["base_url"], timeout=2) as response:
                            if response.status == 200:
                                break
                    except OSError:
                        time.sleep(1)
                else:
                    raise RuntimeError("Vite not ready in 90s")
            if consent is not None and consent.poll() is not None:
                raise RuntimeError("macOS fixture consent monitor exited; see macos-fixture-consent.log")
            outcome["stage"] = "cases"
            write_json(args.report / "ci-outcome.json", outcome)
            command = [sys.executable, "-m", "qa_ui_auto", "run", "--selection", str(args.selection),
                       "--selection-entry", args.entry, "--config", str(cfg_path), "--report-dir", str(args.report),
                       "--keep-runs", "0", "--mode", entry["mode"]]
            # Keep the interpreter/process owning the runner receipt unchanged.
            runner_log = stack.enter_context((args.report / "runner.log").open("w", encoding="utf-8"))
            case_process = launch(stack, command, stdout=runner_log, stderr=subprocess.STDOUT)
            runner_exit_code = case_process.wait()
            outcome.update(_classify_runner_result(args.report, runner_exit_code))
            outcome["stage"] = "complete"
    except BaseException as exc:
        outcome.update(exit_code=2, error=f"{type(exc).__name__}: {exc}")
        print(outcome["error"], file=sys.stderr)
    finally:
        write_json(args.report / "ci-outcome.json", outcome)
    return outcome["exit_code"]


if __name__ == "__main__":
    raise SystemExit(main())
