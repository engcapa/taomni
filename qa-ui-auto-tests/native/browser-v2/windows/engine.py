"""Windows CEF control-window observation with a strict blank-page release gate."""
from __future__ import annotations

import _winapi
import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
import re
import secrets
import time

from PIL import ImageGrab
import psutil

from candidate import CLIENT, EXE, HOST, VERSION, require
from engine_receipt import copy_logs, engine_receipt
from package_qa import guarded_cleanup
from job_timeline import (
    LIMIT, JobTimeline, SERVICE, error_kind, failure_roles, open_member, process_status, reviewed_switches,
)
from topology import Topology, host_receipt
from service_labels import UNKNOWN_LAUNCHES
from probe_modes import INSTALL_WINDOW, MODES
from source_evidence import SourceEvidence
from installation_copy import authorize_installation_copy, check_permissions, public_files
from loader_install import observes_install_permission
from network_profile import network_profile
from runtime_tree import check_tree, inventory, verify_for_launch
from network_sandbox import authorize_runtime, network_sid, observed_access, profile_observation, seed_profile
from sandbox_access import token_evidence
from win_process import Job, LocalPipe, api, checked, close

user = c.WinDLL("user32", use_last_error=True)
window_pid = api(user, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
visible = api(user, "IsWindowVisible", w.BOOL, w.HWND)
dpi = api(user, "GetDpiForWindow", w.UINT, w.HWND)
top_level = api(user, "GetAncestor", w.HWND, w.HWND, w.UINT)
BOOTSTRAP = "bootstrap " + VERSION + " 289b33a8be8a12a3"
LAUNCHES = UNKNOWN_LAUNCHES | {"launch " + role for role in
                              ("renderer", "gpu", "storage", "network", "unverified-network")}


def private_environment(cwd: Path, nonce: str) -> dict:
    require(re.fullmatch(r"run-[0-9a-f]{16}", cwd.name) and cwd.resolve() == cwd,
            "a separate QA data directory is required")
    system = os.environ["SystemRoot"]
    env = {
        "SystemRoot": system, "WINDIR": system, "PATH": str(Path(system) / "System32"),
        "TAOMNI_CEF_QA_PIPE": nonce, "TAOMNI_CEF_QA_RUN_ID": cwd.name[4:],
    }
    for name, relative in (("LOCALAPPDATA", "local"), ("APPDATA", "roaming"), ("USERPROFILE", "user"),
                           ("TEMP", "temp"), ("TMP", "temp")):
        path = cwd / relative
        path.mkdir(exist_ok=True)
        env[name] = str(path)
    return env


def observe_members(job: Job, runtime: Path, browser_pid: int | None = None) -> list[dict]:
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
            result.append({"pid": pid, **classification, "parentPid": parent, "privateSettingsCleared": True,
                           **token, "rssBytes": process.memory_info().rss, "handles": process.num_handles()})
            require(process_status(handle) is None, "exited during CEF census")
        finally:
            close(handle)
    require(job.members() == pids | {job.pid}, "CEF process tree changed during the census")
    return result


def check_sandbox(members: list[dict], expected_sid: str) -> None:
    roles = [item["role"] for item in members]
    require(roles.count("browser") == 1 and roles.count("gpu-process") == 1 and "renderer" in roles,
            "missing or duplicate principal CEF roles")
    networks = [item for item in members if item.get("service") == SERVICE]
    require(len(networks) == 1, "expected one network service")
    network = networks[0]
    require(network["role"] == "utility" and network["sandbox"] == "network"
            and network["appContainer"] and network.get("containerSid") == expected_sid
            and network.get("lpac") is True and "lpacProbeError" not in network,
            "network service not isolated in its own low-privilege AppContainer")
    for item in members:
        role = item["role"]
        if role == "browser":
            continue
        require(role in {"renderer", "gpu-process", "utility"}, "unreviewed role " + role)
        if item is network:
            require(item["integrityRid"] <= 4096, "unexpected network integrity level")
            continue
        if role == "utility":
            require(item.get("service") == "storage.mojom.StorageService"
                    and item.get("sandbox") == "service", "unreviewed utility service")
        maximum = 4096 if role == "gpu-process" else 0
        require(item["integrityRid"] <= maximum and item["restricted"],
                "insufficient effective sandbox on " + role)


def loaded_libraries(pid: int, runtime: Path) -> list[str]:
    expected = {CLIENT, "chrome_elf.dll", "libcef.dll"}
    found = set()
    for entry in psutil.Process(pid).memory_maps(grouped=True):
        path = Path(entry.path)
        if path.name.lower() in expected:
            require(path.resolve() == runtime / path.name, "unexpected CEF library location")
            found.add(path.name.lower())
    require(found == expected, "missing mapped CEF libraries " + repr(expected - found))
    return sorted(found)


def window_receipt(hwnd: int, pid: int) -> dict:
    owner = w.DWORD()
    checked(window_pid(hwnd, c.byref(owner)))
    require(owner.value == pid and bool(visible(hwnd)), "missing visible window or owner mismatch")
    require(top_level(hwnd, 2) == hwnd and dpi(hwnd) > 0, "control window is not a top level HWND")
    return {"ownerPid": pid, "hwnd": hwnd, "dpi": dpi(hwnd), "topLevel": True}


def frame(hwnd: int, path: Path) -> bool:
    # Capture this HWND only. No desktop-wide screenshot or user content.
    image = ImageGrab.grab(window=hwnd)
    image.save(path)
    colors = dict((rgb, count) for count, rgb in image.getcolors(1 << 20) or [])
    return (colors.get((23, 55, 86), 0) > image.width * image.height // 3
            and colors.get((93, 225, 191), 0) > 500 and colors.get((255, 255, 255), 0) > 500)


def client_error(line: str, phase: str) -> dict | None:
    if line in {"create-error", "heartbeat-expired"}:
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


def check_shutdown(line: str, phase: str, seen: set[str]) -> None:
    require(phase == "closing" and line in {"closed", "shutdown"} and line not in seen
            and (line == "closed" or "closed" in seen), "unexpected client shutdown")


def check_history(record: dict, live: list[dict] | None = None) -> None:
    # Fast child exits may not leave a process in the live census. A process
    # already observed running outside its sandbox invalidates the run even if
    # a later replacement has a correct token. The live census is still required.
    trace = record.get("jobTimeline", {})
    require(not trace.get("readerError") and not trace.get("truncated") and not trace.get("unmatchedExits"),
            "incomplete Job observation")
    require(not any(event["event"] in UNKNOWN_LAUNCHES | {"launch unverified-network"}
                    for event in record["events"]), "unverified service launch in Job history")
    # The Job observer can be updating its entries on a second thread.
    # Evaluate a snapshot and fail closed on missing or incomplete samples.
    rows = [item.copy() for item in trace.get("processes", ())]
    by_pid = {item.get("pid"): item for item in rows}
    require(rows and len(rows) == len(by_pid)
            and all(type(pid) is int and 0 < pid < 2**32 for pid in by_pid),
            "missing or reused process ID in Job history")
    hosted = record.get("layout") == "small-host"
    browser = record.get("browserPid") if hosted else record.get("pid")
    require([item["pid"] for item in rows if item.get("role") == "browser"] == [browser]
            and [item["pid"] for item in rows if item.get("role") == "host"]
            == ([record.get("pid")] if hosted else []), "wrong principal in Job history")
    for item in rows:
        require(item.get("role") in {"host", "browser", "renderer", "gpu-process", "utility"}
                and "integrityRid" in item and not item.get("tokenError")
                and not item.get("sampleError") and not item.get("openError"),
                "unclassified process in Job history")
        require(item.get("exitCode", 0) < 0x80000000 and item.get("exitNotice") != "abnormal",
                "abnormal exit in Job history")
        if item["role"] != "utility":
            require("service" not in item and "sandbox" not in item, "ambiguous role in Job history")
        if item["role"] in {"renderer", "gpu-process", "utility"} and item.get("service") != SERVICE:
            # Chromium may lower the integrity level again after the loader
            # starts. All these primary tokens must already be restricted.
            # The separate live census still requires untrusted renderer
            # and storage integrity at blank, release and first paint.
            require(item.get("restricted") is True and 0 <= item["integrityRid"] <= 4096,
                    "unrestricted or elevated child in Job history")
        if item.get("role") == "utility":
            if item.get("service") == SERVICE:
                require(item.get("sandbox") == "network" and item.get("appContainer")
                        and item.get("containerSid") == record["expectedNetworkSid"]
                        and item.get("lpac") is True and "lpacProbeError" not in item
                        and 0 <= item["integrityRid"] <= 4096,
                        "unverified network service in Job history")
                if record.get("mode") == INSTALL_WINDOW:
                    require(item.get("installCapability") is True and "installCapabilityError" not in item,
                            "missing installation capability in Job history")
            else:
                require(item.get("service") == "storage.mojom.StorageService"
                        and item.get("sandbox") == "service", "unreviewed utility in Job history")
    if live is None:
        return
    live_pids = {item.get("pid") for item in live}
    require(len(live_pids) == len(live), "duplicate live member in Job census")
    for item in live:
        if record.get("mode") == INSTALL_WINDOW and item.get("service") == SERVICE:
            require(item.get("installCapability") is True, "missing live installation capability")
        observed = by_pid.get(item.get("pid"))
        require(observed is not None and "exitCode" not in observed and "exitNotice" not in observed
                and all(observed.get(key) == item.get(key) for key in ("role", "service", "sandbox")),
                "live census disagrees with Job history")
    if hosted:
        require("exitCode" not in by_pid[record["pid"]] and "exitNotice" not in by_pid[record["pid"]],
                "host already exited in Job history")
        live_pids.add(record["pid"])
    require(all(pid in live_pids or "exitCode" in item for pid, item in by_pid.items()),
            "Job member disappeared without exit status")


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


def exercise(job: Job, pipe: LocalPipe, runtime: Path, output: Path, mode: str,
             record: dict, started: float) -> None:
    events = record["events"]
    topology = Topology(job, runtime, record, mode.startswith("host-"))
    action = mode.removeprefix("host-")
    hwnd = 0
    phase = record["phase"] = "starting"
    ping_sent = None
    ping_at = 0.0

    def mark(event):
        events.append({"event": event, "ms": round((time.monotonic() - started) * 1000, 2)})
        print(event, events[-1]["ms"], flush=True)

    seen = set()
    while time.monotonic() - started < 25:
        for line in pipe.receive(job.pid):
            if topology.event(line, phase, seen):
                mark(line)
                seen.add(line)
                continue
            failure = client_error(line, phase)
            if failure:
                record["clientError"] = failure
                mark(line)
                raise ValueError(f"CEF {line} during {phase}")
            require(line == BOOTSTRAP or re.fullmatch(r"window [1-9][0-9]{0,19}", line)
                    or line in LAUNCHES or line in {"blank", "profile-ready", "heartbeat",
                                                    "loaded", "script-ready", "closed", "shutdown"},
                    "unexpected CEF client event")
            mark(line)
            if line.startswith("bootstrap "):
                require(len(seen) == int(topology.hosted) and line == BOOTSTRAP, "wrong or repeated bootstrap")
            elif line in LAUNCHES:
                require(BOOTSTRAP in seen, "launch before bootstrap")
                require(line not in UNKNOWN_LAUNCHES, "unreviewed child process")
            elif line == "profile-ready":
                require(BOOTSTRAP in seen and line not in seen and not hwnd, "unexpected CEF profile")
            elif line == "heartbeat":
                require(ping_sent is not None and phase in {"checking", "loading"}, "unsolicited heartbeat")
                now = time.monotonic()
                record.setdefault("heartbeatMs", []).append(round((now - ping_sent) * 1000, 2))
                ping_sent, ping_at = None, now + 1
            elif line.startswith("window "):
                require("profile-ready" in seen and not hwnd, "unexpected control window")
                hwnd = int(line.split()[1])
                require(hwnd <= 2**64 - 1, "invalid window handle")
            elif line == "blank":
                require(hwnd and phase == "starting" and line not in seen, "unexpected blank document")
            elif line in {"loaded", "script-ready"}:
                require(phase == "loading", "fixture arrived outside release phase")
            elif line in {"closed", "shutdown"}:
                check_shutdown(line, phase, seen)
            seen.add(line)
        status = job.exit_status()
        if status is not None:
            # A client can write its last receipt between polling and exit.
            # Drain the already-connected pipe before classifying completion.
            if phase == "closing":
                for final in pipe.receive(job.pid):
                    if not topology.event(final, phase, seen):
                        check_shutdown(final, phase, seen)
                    seen.add(final)
                    mark(final)
            record["exitCode"] = status
            require(status == 0 and phase == "closing" and {"closed", "shutdown"} <= seen,
                    f"unexpected bootstrap exit {status:#x} during {phase}")
            topology.verify_exit(seen)
            job.wait_empty()
            mark("normal-exit")
            return
        if phase == "starting" and hwnd and "blank" in seen and BOOTSTRAP in seen:
            record["window"] = window_receipt(hwnd, topology.browser_pid)
            record["mapped"] = loaded_libraries(topology.browser_pid, runtime)
            record["blank"] = observe_members(job, runtime, topology.browser_pid)
            check_sandbox(record["blank"], record["expectedNetworkSid"])
            check_history(record, record["blank"])
            if action in {"deny", "registered-deny"}:
                require("loaded" not in seen and "script-ready" not in seen, "early fixture release")
                job.terminate()
                mark("denied-before-fixture")
                return
            phase = record["phase"] = "checking"
        if phase in {"checking", "loading"}:
            now = time.monotonic()
            if ping_sent is not None and now - ping_sent >= 3:
                raise TimeoutError("CEF UI heartbeat did not return")
            if ping_sent is None and now >= ping_at:
                pipe.command(b"H")
                ping_sent = now
                mark("heartbeat-sent")
        if phase == "checking" and ping_sent is None and record.get("heartbeatMs"):
            # No acknowledgement can replace a fresh census before release.
            record["release"] = observe_members(job, runtime, topology.browser_pid)
            check_sandbox(record["release"], record["expectedNetworkSid"])
            check_history(record, record["release"])
            pipe.command(b"F")
            mark("released")
            phase = record["phase"] = "loading"
        if phase == "loading" and ping_sent is None and {"loaded", "script-ready"} <= seen:
            window_receipt(hwnd, topology.browser_pid)
            if frame(hwnd, output / "window.png"):
                mark("visible")
                record["fixture"] = observe_members(job, runtime, topology.browser_pid)
                check_sandbox(record["fixture"], record["expectedNetworkSid"])
                check_history(record, record["fixture"])
                if mode == "host-crash":
                    # Terminate only the small host. Its private kill-on-close
                    # Job must release CEF while the outer supervisor survives.
                    _winapi.TerminateProcess(job.process, 94)
                    job.wait_empty()
                    require(job.exit_status() == 94, "unexpected small host crash result")
                    record["exitCode"] = 94
                    mark("host-crashed-job-empty")
                    return
                if action == "stop":
                    job.terminate()
                    mark("forced-exit")
                    return
                pipe.command(b"Q")
                phase = record["phase"] = "closing"
            else:
                time.sleep(0.04)
        time.sleep(0.005)
    raise TimeoutError("CEF control timeout during " + phase)


def run_control(runtime: Path, output: Path, cwd: Path, record: dict, sources: SourceEvidence) -> None:
    mode = record["mode"]
    record["phase"] = "prepare-job"
    with LocalPipe() as pipe, Job() as job, network_profile(
            runtime, record, precreate=mode in {INSTALL_WINDOW, "registered-deny"}):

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
            record["phase"] = "verify-controller"
            sources.recheck()
            record["phase"] = "observe-job"
            started = time.monotonic()
            with JobTimeline(job, runtime, started, record):
                record["phase"] = "launch"
                job.launch(runtime / (HOST if mode.startswith("host-") else EXE), cwd, environment)
                record["pid"] = job.pid
                with guarded_cleanup("engine and Job stop failed", stop):
                    try:
                        exercise(job, pipe, runtime, output, mode, record, started)
                    except Exception as primary:
                        try:
                            capture_failure(job, runtime, record, started)
                        except Exception as secondary:
                            raise ExceptionGroup("engine and failure snapshot failed",
                                                 [primary, secondary]) from None
                        raise
                    record["phase"] = "cleanup"


def run_engine(package, runtime: Path, output: Path, mode: str, *, sources: SourceEvidence) -> None:
    require(mode in MODES, "unsupported engine mode")
    with engine_receipt(output, mode, package.digest, sources) as record:
        install = mode == INSTALL_WINDOW
        if install:
            record["installationAccess"] = authorize_installation_copy(package, runtime)
            expected_sid = network_sid(runtime / EXE)
        else:
            expected_sid = authorize_runtime(runtime)
        record["expectedNetworkSid"] = expected_sid
        record["phase"] = "verify-runtime"
        verify_for_launch(package, runtime)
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
            if not install:
                record["phase"] = "verify-access"
                record["networkCodeAccess"] = observed_access(runtime, expected_sid)
                require(all(all(item.values()) for item in record["networkCodeAccess"].values()),
                        "missing inherited RX on network service files")
            run_control(runtime, output, cwd, record, sources)
            record["phase"] = "verify-job"
            require(not record["remainingBeforeCleanup"] and not record["remainingAfterCleanup"],
                    "owned processes required unexpected cleanup")
            check_history(record)
            record["phase"] = "verify-profile"
            profile = record["networkProfile"] = profile_observation(cwd, runtime)
            require(profile.get("requested") and not profile.get("failedLaunchVersion"),
                    "network sandbox was disabled or failed during the run")
            require(profile["defaultCreated"] and not profile["stateBesideExecutable"],
                    "CEF did not use its independent profile")
            record["phase"] = "verify-code"
            check_tree(runtime, inventory(package))
            if install:
                check_permissions(runtime, public_files(package), applied=True)
            record["codeIntact"] = True
            record["phase"] = "collect-logs"
        record["phase"] = "completed"
        record["passed"] = True
