"""Windows CEF control-window observation with a strict blank-page release gate."""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import re
import secrets
import time

from PIL import ImageGrab
import psutil

from candidate import CLIENT, EXE, VERSION, require
from job_timeline import JobTimeline, SERVICE, error_kind, reviewed_switches
from runtime_tree import verify_for_launch
from network_sandbox import authorize_runtime, observed_access, seed_profile, state_after
from win_process import Job, LocalPipe, api, checked, inspect_token

user = c.WinDLL("user32", use_last_error=True)
window_pid = api(user, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
visible = api(user, "IsWindowVisible", w.BOOL, w.HWND)
dpi = api(user, "GetDpiForWindow", w.UINT, w.HWND)
top_level = api(user, "GetAncestor", w.HWND, w.HWND, w.UINT)
BOOTSTRAP = "bootstrap " + VERSION + " 289b33a8be8a12a3"


def private_environment(cwd: Path, nonce: str) -> dict:
    system = os.environ["SystemRoot"]
    env = {
        "SystemRoot": system, "WINDIR": system, "PATH": str(Path(system) / "System32"),
        "TAOMNI_CEF_QA_PIPE": nonce,
    }
    for name, relative in (("LOCALAPPDATA", "local"), ("APPDATA", "roaming"), ("USERPROFILE", "user"),
                           ("TEMP", "temp"), ("TMP", "temp")):
        path = cwd / relative
        path.mkdir(exist_ok=True)
        env[name] = str(path)
    return env


def observe_members(job: Job, runtime: Path) -> list[dict]:
    result = []
    for pid in sorted(job.members()):
        process = psutil.Process(pid)
        require(Path(process.exe()).resolve() == runtime / EXE, "job image outside verified runtime")
        args = process.cmdline()
        require(bool(args), "missing observed command")
        classification = reviewed_switches(args[1:])
        parent = process.ppid()
        if pid == job.pid:
            require(classification["role"] == "browser" and parent == os.getpid(),
                    "bootstrap must be the supervisor's browser child")
        else:
            require(classification["role"] != "browser" and parent == job.pid,
                    "unreviewed CEF process ancestry")
        item = {"pid": pid, **classification, "parentPid": parent, **inspect_token(pid),
                "rssBytes": process.memory_info().rss, "handles": process.num_handles()}
        result.append(item)
    return result


def check_sandbox(members: list[dict], expected_sid: str) -> None:
    roles = [item["role"] for item in members]
    require(roles.count("browser") == 1 and roles.count("gpu-process") == 1 and "renderer" in roles,
            "missing or duplicate principal CEF roles")
    networks = [item for item in members if item.get("service") == SERVICE]
    require(len(networks) == 1, "expected one network service")
    network = networks[0]
    require(network["role"] == "utility" and network["sandbox"] == "network"
            and network["appContainer"] and network.get("containerSid") == expected_sid,
            "network service not isolated in its own AppContainer")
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
    if line == "create-error":
        return {"phase": phase, "event": line}
    parsed = re.fullmatch(r"(load-error|renderer-exit|initialize-error) (-?[0-9]{1,10})", line)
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
        snapshot["members"] = observe_members(job, runtime)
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
    hwnd = 0
    phase = "starting"

    def mark(event):
        events.append({"event": event, "ms": round((time.monotonic() - started) * 1000, 2)})
        print(event, events[-1]["ms"], flush=True)

    seen = set()
    while time.monotonic() - started < 25:
        for line in pipe.receive(job.pid):
            failure = client_error(line, phase)
            if failure:
                record["clientError"] = failure
                mark(line)
                raise ValueError(f"CEF {line} during {phase}")
            require(line == BOOTSTRAP or re.fullmatch(r"window [1-9][0-9]{0,19}", line)
                    or line in {"blank", "loaded", "script-ready", "closed", "shutdown"},
                    "unexpected CEF client event")
            mark(line)
            if line.startswith("bootstrap "):
                require(not seen and line == BOOTSTRAP, "wrong or repeated bootstrap")
            elif line.startswith("window "):
                require(BOOTSTRAP in seen and not hwnd, "unexpected control window")
                hwnd = int(line.split()[1])
                require(hwnd <= 2**64 - 1, "invalid window handle")
            elif line == "blank":
                require(hwnd and phase == "starting", "unexpected blank document")
            elif line in {"loaded", "script-ready"}:
                require(phase == "loading", "fixture arrived outside release phase")
            elif line in {"closed", "shutdown"}:
                require(phase == "closing", "unexpected client shutdown")
            seen.add(line)
        status = job.exit_status()
        if status is not None:
            # A client can write its last receipt between polling and exit.
            # Drain the already-connected pipe before classifying completion.
            if phase == "closing":
                for final in pipe.receive(job.pid):
                    require(final in {"closed", "shutdown"}, "unexpected final receipt")
                    seen.add(final)
                    mark(final)
            record["exitCode"] = status
            require(status == 0 and phase == "closing" and {"closed", "shutdown"} <= seen,
                    f"unexpected bootstrap exit {status:#x} during {phase}")
            job.wait_empty()
            mark("normal-exit")
            return
        if phase == "starting" and hwnd and "blank" in seen and BOOTSTRAP in seen:
            record["window"] = window_receipt(hwnd, job.pid)
            record["mapped"] = loaded_libraries(job.pid, runtime)
            record["blank"] = observe_members(job, runtime)
            check_sandbox(record["blank"], record["expectedNetworkSid"])
            if mode == "deny":
                require("loaded" not in seen and "script-ready" not in seen, "early fixture release")
                job.terminate()
                mark("denied-before-fixture")
                return
            pipe.command(b"F")
            mark("released")
            phase = "loading"
        if phase == "loading" and {"loaded", "script-ready"} <= seen:
            window_receipt(hwnd, job.pid)
            if frame(hwnd, output / "window.png"):
                mark("visible")
                record["fixture"] = observe_members(job, runtime)
                check_sandbox(record["fixture"], record["expectedNetworkSid"])
                if mode == "stop":
                    job.terminate()
                    mark("forced-exit")
                    return
                pipe.command(b"Q")
                phase = "closing"
            else:
                time.sleep(0.04)
        time.sleep(0.005)
    raise TimeoutError("CEF control timeout during " + phase)


def run_engine(package, runtime: Path, output: Path, mode: str) -> None:
    require(mode in {"window", "stop", "deny"}, "unsupported engine mode")
    output.mkdir()
    expected_sid = authorize_runtime(runtime)
    verify_for_launch(package, runtime)
    cwd = package.directory.parents[3] / ("run-" + secrets.token_hex(8))
    cwd.mkdir()
    seed_profile(cwd)
    record = {"mode": mode, "expectedNetworkSid": expected_sid, "archiveSha256": package.digest,
              "events": [], "passed": False}
    try:
        record["networkCodeAccess"] = observed_access(runtime, expected_sid)
        require(all(record["networkCodeAccess"].values()), "missing inherited RX on network service files")
        with LocalPipe() as pipe, Job() as job:
            environment = private_environment(cwd, pipe.nonce)
            started = time.monotonic()
            with JobTimeline(job, runtime, started, record):
                job.launch(runtime / EXE, cwd, environment)
                record["pid"] = job.pid
                try:
                    exercise(job, pipe, runtime, output, mode, record, started)
                except Exception:
                    capture_failure(job, runtime, record, started)
                    raise
                finally:
                    record["remainingBeforeCleanup"] = sorted(job.members())
                    if job.members():
                        job.terminate()
                    record["remainingAfterCleanup"] = sorted(job.members())
        require(not record["remainingBeforeCleanup"] and not record["remainingAfterCleanup"],
                "owned processes required unexpected cleanup")
        record["networkProfile"] = state_after(cwd)
        require(record["networkProfile"].get("requested")
                and not record["networkProfile"].get("failedLaunchVersion"),
                "network sandbox was disabled or failed during the run")
        record["passed"] = True
    except Exception as error:
        record["error"] = str(error)
        print("Observation failed", error, flush=True)
        raise
    finally:
        record["networkProfile"] = state_after(cwd)
        for log in [cwd / "cef.log", runtime / "debug.log"]:
            if log.is_file() and log.resolve() == log and log.stat().st_size < 1024**2:
                text = log.read_text("utf-8", errors="replace")
                (output / log.name).write_text(text.replace(str(package.root), "<qa>"), "utf-8")
        (output / "engine.json").write_text(json.dumps(record, indent=2), "utf-8")
