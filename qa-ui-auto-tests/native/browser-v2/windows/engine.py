"""Windows CEF control-window observation with a strict blank-page release gate."""
from __future__ import annotations

import _winapi
from contextlib import ExitStack
import os
from pathlib import Path
import re
import secrets
import time

import psutil

from candidate import EXE, HOST, VERSION, bootstrap, distribution, require
from engine_window import frame, loaded_libraries, window_receipt
from engine_protocol import (
    BOOTSTRAP, CONTROL_MS, WORKBENCH_MS, HEARTBEAT_MS, LAUNCHES, check_candidate, check_history, check_sandbox, check_shutdown,
)
from engine_receipt import copy_logs, engine_receipt
from package_qa import guarded_cleanup
from job_timeline import (
    LIMIT, JobTimeline, SERVICE, error_kind, failure_roles, open_member, process_status, reviewed_switches,
)
from topology import Topology, host_receipt
from service_labels import UNKNOWN_LAUNCHES
from probe_modes import (
    ENGINE_MODES, INSTALL_MODES, ISOLATED, MODES, NETWORK_CHECKS, OFFSCREEN_RENDERING, SDK_CONTAINER,
    SDK_OFFSCREEN, SDK_SERVICE, STANDARD_SIGNED, STARTUP_DIRECTORY, WORKBENCH_MODES,
)
from network_stability import REPLIES, check_mode, observe_service
from network_directory import prepare_directory, check_directory
from offscreen_frames import receive
from startup_policy import check_comparison, observe_comparison, private_environment
from source_evidence import SourceEvidence
from installation_copy import authorize_installation_copy, check_permissions, public_files
from loader_install import observes_install_permission
from network_profile import network_profile
from runtime_tree import check_tree, inventory, verify_for_launch
from network_sandbox import authorize_runtime, network_sid, observed_access, profile_observation, seed_profile
from sandbox_access import directory_access, token_evidence
from win_process import Job, LocalPipe, close


def observe_members(job: Job, runtime: Path, browser_pid: int | None = None,
                    *, mode: str = "window", cwd: Path | None = None, network_only: bool = False) -> list[dict]:
    browser_pid = browser_pid or job.pid
    hosted = browser_pid != job.pid
    pids = job.members()
    require(browser_pid in pids and job.pid in pids, "missing principal process")
    if hosted:
        host_receipt(job, browser_pid, runtime)
        pids.remove(job.pid)
    result = []
    for pid in sorted(pids):
        # Pin membership before querying the image, command, parent or
        # environment. No private value is retained in the receipt.
        handle = open_member(job, pid)
        try:
            require(process_status(handle) is None, "exited before CEF census")
            process = psutil.Process(pid)
            require(Path(process.exe()).resolve() == runtime / EXE, "job image outside verified runtime")
            env = process.environ()
            require(not any(key.upper().startswith("TAOMNI_CEF_QA_") for key in env),
                    "child inherited a private supervisor setting")
            args = process.cmdline()
            require(bool(args), "missing observed command")
            classification = reviewed_switches(args[1:])
            if mode in STARTUP_DIRECTORY:
                require(cwd is not None, "missing startup directory")
                if not network_only or classification.get("service") == SERVICE:
                    observe_comparison(process, args[1:], classification, cwd, mode)
            parent = process.ppid()
            if pid == browser_pid:
                require(classification["role"] == "browser" and parent == (job.pid if hosted else os.getpid()),
                        "bootstrap must be the supervisor's browser child")
            else:
                require(classification["role"] != "browser" and parent == browser_pid,
                        "unreviewed CEF process ancestry")
            token = token_evidence(handle)
            if classification.get("service") == SERVICE and token.get("appContainer"):
                token["installCapability"] = observes_install_permission(handle)
                if mode in STANDARD_SIGNED or mode in SDK_OFFSCREEN:
                    token["directoryAccess"] = directory_access(handle, runtime, cwd)
            result.append({"pid": pid, **classification, "parentPid": parent, "privateSettingsCleared": True,
                           **token, "rssBytes": process.memory_info().rss, "handles": process.num_handles()})
            require(process_status(handle) is None, "exited during CEF census")
        finally:
            close(handle)
    require(job.members() == pids | {job.pid}, "CEF process tree changed during the census")
    return result


def client_error(line: str, phase: str) -> dict | None:
    if line in {"create-error", "heartbeat-expired", "frame-error", "network-error"}:
        return {"phase": phase, "event": line}
    parsed = re.fullmatch(r"(load-error|renderer-exit|initialize-error|profile-error) (-?[0-9]{1,10})", line)
    if not parsed:
        return None
    event, value = parsed.groups()
    code = int(value)
    require(-(2**31) <= code < 2**31, "invalid CEF callback code")
    item = {"phase": phase, "event": event, "code": code}
    if event == "load-error" and code == -3:
        item["name"] = "ERR_ABORTED"
    return item


def capture_failure(job: Job, runtime: Path, record: dict, started: float) -> None:
    """A failed observation stays failed, even if the error path exits cleanly."""
    snapshot = record["failureSnapshot"] = {"ms": round((time.monotonic() - started) * 1000, 2)}
    try:
        snapshot["pids"] = sorted(job.members())
        snapshot["roles"] = failure_roles(job, runtime, snapshot["pids"])
        if len(snapshot["pids"]) > LIMIT:
            snapshot["rolesTruncated"] = True
        snapshot["members"] = observe_members(job, runtime, record.get("browserPid"))
    except (OSError, psutil.Error, ValueError) as error:
        snapshot["censusError"] = error_kind(error)
    if "clientError" in record:
        # This compiled client requests its own close after OnLoadError.
        # Let Windows report natural exits before killing any survivors.
        deadline = time.monotonic() + 1.5
        while time.monotonic() < deadline and job.exit_status() is None:
            time.sleep(0.005)
    status = job.exit_status()
    if status is not None:
        record["exitCode"] = status


def elapsed_ms(started: float, now: float) -> float:
    return round((now - started) * 1000, 2)


def check_time(started: float, record: dict, *, heartbeat: float | None = None,
               written: bytes | None = None) -> float:
    """Sample after blocking observations and on both sides of a command.

    A completed write cannot be recalled. Document it even when the deadline
    prevents recording a successful release or accepting a subsequent reply.
    Cleanup must still run when the control budget has been exhausted.
    """
    now = time.monotonic()
    elapsed = elapsed_ms(started, now)
    interactive = record.get("mode") in WORKBENCH_MODES and "workbench" in record
    if elapsed >= (WORKBENCH_MS if interactive else CONTROL_MS):
        error = "CEF control timeout during " + record["phase"]
    elif heartbeat is not None and elapsed_ms(heartbeat, now) >= HEARTBEAT_MS:
        error = "CEF UI heartbeat did not return"
    else:
        return now
    if written is not None:
        record["lateCommand"] = {"command": written.decode("ascii"), "ms": elapsed}
    raise TimeoutError(error)


def exercise(job: Job, pipe: LocalPipe, runtime: Path, output: Path, mode: str,
             record: dict, started: float, cwd: Path | None = None, bridge=None) -> None:
    offscreen = mode in OFFSCREEN_RENDERING
    events = record["events"]
    topology = Topology(job, runtime, record, mode.startswith("host-"))
    action = mode.removeprefix("host-")
    sdk_blank = record.get("purpose") == "sdk-blank-only"
    service_only = mode == SDK_SERVICE
    network_check = mode in NETWORK_CHECKS
    if network_check or mode in STANDARD_SIGNED:
        require(mode == record.get("mode"), "network control mode mismatch")
    if network_check:
        check_mode(record)
        record["networkPids"] = []
    expected = bootstrap(record.get("cef", VERSION))
    hwnd = 0
    phase = record["phase"] = "starting"
    ping_sent = None
    ping_at = 0.0

    def census(name):
        if mode in STARTUP_DIRECTORY:
            check_directory(cwd, runtime)
            members = observe_members(job, runtime, topology.browser_pid, mode=mode, cwd=cwd)
        else:
            members = observe_members(job, runtime, topology.browser_pid)
        record[name] = members
        if network_check:
            record["networkPids"].append(observe_service(record, members))
        elif mode in STANDARD_SIGNED:
            check_candidate(record, members)
        else:
            check_sandbox(members, record["expectedNetworkSid"])
            check_history(record, members)
        check_comparison(record, members)

    def mark(event, observed=None):
        now = check_time(started, record) if observed is None else observed
        events.append({"event": event, "ms": elapsed_ms(started, now)})
        print(event, events[-1]["ms"], flush=True)

    def send(command, event=None):
        require(not sdk_blank, "original SDK controls cannot issue commands")
        sent = check_time(started, record)
        pipe.command(command)
        observed = check_time(started, record, heartbeat=sent if command == b"H" else None, written=command)
        if event:
            mark(event, observed)
        return sent

    seen = set()
    while True:
        check_time(started, record)
        for line in pipe.receive(job.pid):
            if topology.event(line, phase, seen):
                mark(line)
                seen.add(line)
                continue
            if mode in WORKBENCH_MODES and phase in {"interactive", "closing"} and line.startswith(("state ", "view ", "isolated ")):
                bridge.event(line, cwd)
                continue
            failure = client_error(line, phase)
            if failure:
                record["clientError"] = failure
                mark(line)
                raise ValueError(f"CEF {line} during {phase}")
            if line == "denied metrics":
                require(mode in {SDK_CONTAINER, *SDK_OFFSCREEN, SDK_SERVICE, *STANDARD_SIGNED}
                        and expected in seen and "shutdown" not in seen and line not in seen,
                        "unexpected metrics denial")
                mark(line)
                seen.add(line)
                continue
            if service_only and line == "service-ready":
                require(phase == "starting" and "profile-ready" in seen, "unexpected service readiness")
                mark(line)
                record["mapped"] = loaded_libraries(topology.browser_pid, runtime)
                census("serviceStart")
                phase = record["phase"] = "network"
                continue
            if network_check and phase == "network":
                index = len(record["networkPids"])
                if line == "network-complete":
                    require(index == REPLIES + 1, "network check closed too soon")
                    mark(line)
                    phase = record["phase"] = "closing"
                    continue
                if line.startswith("network-reply "):
                    require(index <= REPLIES and line == f"network-reply {index}",
                            "unexpected network response")
                    mark(line)
                    census(f"networkSample{index}")
                    continue
            require(line == expected or re.fullmatch(r"window [1-9][0-9]{0,19}", line)
                    or (offscreen and line in {"offscreen", "frame blank", "frame page", "frame input", "input-ready"})
                    or line in LAUNCHES or line in {"blank", "profile-ready", "heartbeat",
                                                    "loaded", "script-ready", "closed", "shutdown"},
                    "unexpected CEF client event")
            mark(line)
            if line.startswith("bootstrap "):
                require(len(seen) == int(topology.hosted) and line == expected, "wrong or repeated bootstrap")
            elif line in LAUNCHES:
                require(expected in seen, "launch before bootstrap")
                require(line not in UNKNOWN_LAUNCHES, "unreviewed child process")
                require(line != "launch unverified-network", "unverified service launch in Job history")
                if line in {"launch network", "launch gpu"}:
                    require(line not in seen, "restarted GPU or network service")
            elif line == "offscreen":
                require("profile-ready" in seen and line not in seen, "unexpected offscreen owner")
            elif line.startswith("frame "):
                name = line.split()[1]
                stage = {"blank": "starting", "page": "loading", "input": "input"}[name]
                require(phase == stage and "offscreen" in seen and line not in seen,
                        "unexpected offscreen frame")
                receive(cwd, output, record, name)
            elif line == "input-ready":
                require(phase == "input" and line not in seen, "unexpected input acknowledgement")
            elif line == "profile-ready":
                require(expected in seen and line not in seen and not hwnd, "unexpected CEF profile")
            elif line == "heartbeat":
                require(ping_sent is not None and phase in {"checking", "loading", "input", "interactive"}, "unsolicited heartbeat")
                now = check_time(started, record, heartbeat=ping_sent)
                record.setdefault("heartbeatMs", []).append(elapsed_ms(ping_sent, now))
                ping_sent, ping_at = None, now + 1
            elif line.startswith("window "):
                require(not offscreen and not service_only and "profile-ready" in seen and not hwnd, "unexpected control window")
                hwnd = int(line.split()[1])
                require(hwnd <= 2**64 - 1, "invalid window handle")
            elif line == "blank":
                require((hwnd or "offscreen" in seen) and phase == "starting" and line not in seen, "unexpected blank document")
            elif line in {"loaded", "script-ready"}:
                require(phase == "loading" and line not in seen, "fixture arrived outside release phase")
            elif line in {"closed", "shutdown"}:
                check_shutdown(line, phase, seen, service_only=service_only)
            seen.add(line)
        status = job.exit_status()
        check_time(started, record, heartbeat=ping_sent)
        if status is not None:
            # A client can write its last receipt between polling and exit.
            # Drain the already-connected pipe before classifying completion.
            if phase == "closing":
                for final in pipe.receive(job.pid):
                    if mode in WORKBENCH_MODES and final.startswith(("state ", "view ", "isolated ")):
                        bridge.event(final, cwd)
                        continue
                    if not topology.event(final, phase, seen):
                        check_shutdown(final, phase, seen, service_only=service_only)
                    seen.add(final)
                    mark(final)
            record["exitCode"] = status
            terminal = {"shutdown"} if service_only else {"closed", "shutdown"}
            require(status == 0 and phase == "closing" and terminal <= seen,
                    f"unexpected bootstrap exit {status:#x} during {phase}")
            topology.verify_exit(seen)
            check_time(started, record)
            job.wait_empty()
            mark("normal-exit")
            return
        if phase == "starting" and (hwnd or "frame blank" in seen) and "blank" in seen and expected in seen:
            if not offscreen:
                record["window"] = window_receipt(hwnd, topology.browser_pid)
            record["mapped"] = loaded_libraries(topology.browser_pid, runtime)
            census("blank")
            check_time(started, record)
            if network_check:
                phase = record["phase"] = "network"
            elif sdk_blank or action in {"deny", "registered-deny"}:
                require("loaded" not in seen and "script-ready" not in seen, "early fixture release")
                job.terminate()
                mark("denied-before-fixture")
                return
            else:
                phase = record["phase"] = "checking"
        if phase in {"checking", "loading", "input", "interactive"}:
            now = check_time(started, record, heartbeat=ping_sent)
            if ping_sent is None and now >= ping_at:
                ping_sent = send(b"H", "heartbeat-sent")
        if phase == "checking" and ping_sent is None and record.get("heartbeatMs"):
            # No acknowledgement can replace a fresh census before release.
            census("release")
            send(b"F", "released")
            phase = record["phase"] = "loading"
        if phase == "loading" and ping_sent is None and {"loaded", "script-ready"} <= seen:
            if offscreen:
                if "frame page" in seen:
                    census("fixture")
                    send(b"I", "input-sent")
                    phase = record["phase"] = "input"
                else:
                    time.sleep(0.005)
                continue
            window_receipt(hwnd, topology.browser_pid)
            check_time(started, record)
            if frame(hwnd, output / "window.png"):
                mark("visible")
                census("fixture")
                check_time(started, record)
                if mode == "host-crash":
                    # Terminate only the small host. Its private kill-on-close
                    # Job must release CEF while the outer supervisor survives.
                    _winapi.TerminateProcess(job.process, 94)
                    check_time(started, record)
                    job.wait_empty()
                    check_time(started, record)
                    require(job.exit_status() == 94, "unexpected small host crash result")
                    record["exitCode"] = 94
                    mark("host-crashed-job-empty")
                    return
                if action == "stop":
                    job.terminate()
                    mark("forced-exit")
                    return
                send(b"Q")
                phase = record["phase"] = "closing"
            else:
                time.sleep(0.04)
        if phase == "input" and ping_sent is None and {"input-ready", "frame input"} <= seen:
            census("input")
            check_time(started, record)
            if mode in WORKBENCH_MODES:
                require(bridge is not None, "missing paired workbench")
                mark("interactive")
                record["workbench"] = bridge.metrics
                phase = record["phase"] = "interactive"
                bridge.channel.send("ready")
            else:
                send(b"Q")
                phase = record["phase"] = "closing"
        if phase == "interactive":
            if not bridge.closed:
                bridge.poll(pipe.workbench)
            if bridge.closed and ping_sent is None:
                census("workbenchExit")
                mark("workbench-close")
                send(b"Q")
                phase = record["phase"] = "closing"
        time.sleep(0.005)


def run_control(runtime: Path, output: Path, cwd: Path, record: dict, sources: SourceEvidence, bridge=None) -> float:
    mode = record["mode"]
    record["phase"] = "prepare-job"
    with ExitStack() as resources, LocalPipe() as pipe, Job() as job, network_profile(
            runtime, record, precreate=mode in {*INSTALL_MODES, "registered-deny", *NETWORK_CHECKS}):

        def stop():
            record["remainingBeforeCleanup"] = sorted(job.members())
            if job.members():
                job.terminate()

        def confirm_empty():
            # A setup or launch error can also leave a fresh profile.
            # Its cleanup requires an independently observed empty Job.
            if job.members():
                job.terminate()
            record["remainingAfterCleanup"] = sorted(job.members())

        with guarded_cleanup("engine and final Job cleanup failed", confirm_empty):
            environment = private_environment(cwd, pipe.nonce)
            if mode in ISOLATED or mode in NETWORK_CHECKS:
                environment["TAOMNI_CEF_QA_SURFACE"] = mode
            if mode in ENGINE_MODES:
                from signed_engine import EngineControl
                experiment = EngineControl(resources, environment, record, output)
            record["phase"] = "verify-controller"
            sources.recheck()
            record["phase"] = "observe-job"
            started = time.monotonic()
            with JobTimeline(job, runtime, started, record):
                record["phase"] = "launch"
                check_time(started, record)
                job.launch(runtime / (HOST if mode.startswith("host-") else EXE), cwd, environment)
                record["pid"] = job.pid
                with guarded_cleanup("engine and Job stop failed", stop):
                    try:
                        if mode in ENGINE_MODES:
                            experiment.run(job, pipe, runtime, cwd, started, observe_members)
                        else:
                            exercise(job, pipe, runtime, output, mode, record, started, cwd, bridge)
                    except Exception as primary:
                        try:
                            capture_failure(job, runtime, record, started)
                        except Exception as secondary:
                            raise ExceptionGroup("engine and failure snapshot failed",
                                                 [primary, secondary]) from None
                        raise
                    record["phase"] = "cleanup"
    check_time(started, record)
    return started


def run_engine(package, runtime: Path, output: Path, mode: str, *, sources: SourceEvidence, pairing=None) -> None:
    require(mode in MODES, "unsupported engine mode")
    require((mode in WORKBENCH_MODES) == (pairing is not None), "invalid workbench pairing scope")
    with engine_receipt(output, mode, package.digest, sources) as record, ExitStack() as scope:
        install = mode in INSTALL_MODES
        if install:
            record["installationAccess"] = authorize_installation_copy(package, runtime)
            expected_sid = network_sid(runtime / EXE)
        else:
            expected_sid = authorize_runtime(runtime)
        record["expectedNetworkSid"] = expected_sid
        bridge = None
        if pairing is not None:
            # Finish inventory, ACL application and reader checks before the
            # WebView starts waiting. Reverify the signed runtime after pairing.
            record["phase"] = "pair-workbench"
            sources.recheck()
            bridge = scope.enter_context(pairing())
            require(bridge is not None, "missing paired workbench")
        record["phase"] = "verify-runtime"
        verify_for_launch(package, runtime)
        record["cef"] = distribution(package.proof)
        record["phase"] = "seed-profile"
        cwd = package.directory.parents[3] / ("run-" + secrets.token_hex(8))
        cwd.mkdir()

        def observe():
            if "networkProfile" not in record:
                record["networkProfile"] = profile_observation(cwd, runtime)

        def collect():
            copy_logs(cwd, runtime, output, package.root)

        with guarded_cleanup("engine and log collection failed", collect), \
                guarded_cleanup("engine and profile observation failed", observe):
            seed_profile(cwd)
            if mode in ISOLATED:
                prepare_directory(cwd, runtime)
            if not install:
                record["phase"] = "verify-access"
                record["networkCodeAccess"] = observed_access(runtime, expected_sid)
                require(all(all(item.values()) for item in record["networkCodeAccess"].values()),
                        "missing inherited RX on network service files")
            started = run_control(runtime, output, cwd, record, sources, bridge)
            record["phase"] = "verify-job"
            require(not record["remainingBeforeCleanup"] and not record["remainingAfterCleanup"],
                    "owned processes required unexpected cleanup")
            if mode in STANDARD_SIGNED:
                check_candidate(record)
            else:
                check_history(record)
            check_time(started, record)
            record["phase"] = "verify-profile"
            profile = record["networkProfile"] = profile_observation(cwd, runtime)
            require(profile.get("requested") and not profile.get("failedLaunchVersion"),
                    "network sandbox was disabled or failed during the run")
            require(profile["defaultCreated"] and not profile["stateBesideExecutable"],
                    "CEF did not use its independent profile")
            check_time(started, record)
            record["phase"] = "verify-code"
            check_tree(runtime, inventory(package))
            if mode in ISOLATED:
                check_directory(cwd, runtime)
                record["startupDirectoryIntact"] = True
                check_comparison(record, record["fixture"])
            if install:
                check_permissions(runtime, public_files(package), applied=True)
            check_time(started, record)
            record["codeIntact"] = True
            record["phase"] = "collect-logs"
        record["controlElapsedMs"] = elapsed_ms(started, check_time(started, record))
        record["phase"] = "completed"
        record["passed"] = True
