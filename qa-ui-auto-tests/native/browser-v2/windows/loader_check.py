"""Compare a fixed load-time DLL dependency under two Windows sandbox types.

This is a standalone filesystem control. It neither executes CEF nor creates
a trust condition. Build loader/ in the local QA loader-build directory and
pass both SHA-256 values from that build.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import subprocess
import sys
import time

from candidate import EXE, PROJECT, WORK, file_digest, require
from package_qa import PROFILE, SLUG, VERSION, disposable_root

IMAGE = "taomni_loader_control.exe"
MARKER = "taomni_loader_marker.dll"
ACCESS = {"both": {IMAGE, MARKER}, "exe-only": {IMAGE}, "directory-only": set(), "no-tree": set()}
STATUS = {"both": "0x00000000", "exe-only": "0xC0000022",
          "directory-only": "0xC0000022", "no-tree": "0xC0000135"}
MODES = ("container", "lpac")


def validate_hashes(hashes: dict[str, str]) -> None:
    require(set(hashes) == {IMAGE, MARKER} and all(isinstance(value, str)
            and re.fullmatch("[0-9a-f]{64}", value) for value in hashes.values()), "incorrect loader hashes")


def copy_pair(runtime: Path, hashes: dict[str, str]) -> None:
    validate_hashes(hashes)
    for name, digest in hashes.items():
        source = WORK / "loader-build" / name
        target = runtime / name
        require(source.resolve() == source and source.is_file() and source.stat().st_nlink == 1
                and file_digest(source) == digest, "unverified loader control")
        with source.open("rb") as src, target.open("xb") as dest:
            shutil.copyfileobj(src, dest)
        require(file_digest(target) == digest, "changed loader control")


def create_container(runtime: Path, record: dict) -> None:
    """Register only the fresh, capability-free profile owned by this control."""
    import ctypes as c
    from ctypes import wintypes as w
    from network_sandbox import free_sid, network_name, network_sid, userenv, validate_runtime
    from win_process import PTR, api, display_sid

    validate_runtime(runtime)
    name = network_name(runtime / EXE)
    require(record["expectedNetworkSid"] == network_sid(runtime / EXE)
            and record["appContainerLifecycle"]["before"] == {"registered": False, "folder": False},
            "expected an unused loader container")
    create_profile = api(userenv, "CreateAppContainerProfile", w.LONG, w.LPCWSTR,
                         w.LPCWSTR, w.LPCWSTR, PTR, w.DWORD, c.POINTER(PTR))
    sid = PTR()
    result = create_profile(name, "Taomni loader QA", "Temporary offline control", None, 0, c.byref(sid))
    record["createResult"] = f"0x{result & 0xffffffff:08X}"
    require(result == 0 and sid.value, "failed to create the isolated loader profile")
    try:
        require(display_sid(sid.value) == record["expectedNetworkSid"], "incorrect loader package identity")
    finally:
        free_sid(sid)


def configure_access(runtime: Path, hashes: dict[str, str], access: str) -> dict[str, bool]:
    """Change only the two pinned, disposable copies, never their build inputs."""
    from network_sandbox import (authorize_runtime, current_user_sid, file_allow_entries, inherited_rx,
                                 network_sid, READ_EXECUTE, validate_runtime)

    validate_runtime(runtime)
    require(access in ACCESS and set(hashes) == {IMAGE, MARKER}
            and set(runtime.iterdir()) == {runtime / IMAGE, runtime / MARKER},
            "unexpected loader tree")
    sid = network_sid(runtime / EXE)
    for name, digest in hashes.items():
        require(not file_allow_entries(runtime / name, sid) and file_digest(runtime / name) == digest,
                "unexpected initial loader permissions or content")
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    user = current_user_sid()
    if access == "no-tree":
        subprocess.run([str(tool), str(runtime), "/grant", f"*{user}:(OI)(CI)(RX)"],
                       check=True, capture_output=True, timeout=30)
    else:
        require(authorize_runtime(runtime) == sid, "control SID changed")
    grants = file_allow_entries(runtime, sid, directory=True)
    require(grants == ([] if access == "no-tree" else [(3, READ_EXECUTE)]),
            "unexpected runtime directory permissions")
    allowed = {}
    for name in hashes:
        path = runtime / name
        if access != "no-tree":
            require(inherited_rx(path, sid), "missing initial loader RX")
        if name not in ACCESS[access] and access != "no-tree":
            # Freeze inherited permissions, then subtract only the test SID.
            # Across these runs the runtime directory remains traversable.
            for args in (["/inheritance:d"], ["/remove:g", "*" + sid]):
                subprocess.run([str(tool), str(path), *args], check=True, capture_output=True, timeout=30)
        if name not in ACCESS[access]:
            require(not file_allow_entries(path, sid), "retained package grant on a negative control")
        allowed[name] = inherited_rx(path, sid)
        require(allowed[name] == (name in ACCESS[access])
                and any(mask & READ_EXECUTE == READ_EXECUTE for _, mask in file_allow_entries(path, user))
                and file_digest(path) == hashes[name], "incorrect loader access or content")
    return allowed


def execute(hashes: dict[str, str], mode: str, access: str, record: dict) -> None:
    from engine import private_environment
    from job_timeline import JobTimeline
    from network_profile import network_profile
    from network_sandbox import network_name, network_sid, validate_runtime
    from win_process import Job

    require(mode in MODES and access in ACCESS, "unexpected control mode")
    validate_hashes(hashes)
    with disposable_root() as root:
        base = root / PROFILE
        runtime = base / "plugins" / SLUG / "runtime" / (
            VERSION + "-" + hashes[IMAGE][:16] + "-" + secrets.token_hex(8))
        runtime.mkdir(parents=True)
        validate_runtime(runtime)
        copy_pair(runtime, hashes)
        # Use the same path-derived identity scheme as the engine. There is
        # deliberately no bootstrap or client in this fresh control tree.
        require(not (runtime / EXE).exists(), "unexpected engine in loader control")
        sid = network_sid(runtime / EXE)
        record.update({"mode": mode, "access": access, "expectedNetworkSid": sid,
                       "runtimeLength": len(str(runtime))})
        record["fileRx"] = configure_access(runtime, hashes, access)
        record["directoryRx"] = access != "no-tree"
        cwd = base / ("run-" + secrets.token_hex(8))
        cwd.mkdir()
        env = private_environment(cwd, secrets.token_hex(16))
        env = {key: value for key, value in env.items() if not key.startswith("TAOMNI_CEF_QA_")}
        env.update(TAOMNI_LOADER_MODE=mode, TAOMNI_LOADER_TEST=network_name(runtime / EXE))
        with network_profile(runtime, record), Job() as job:
            try:
                create_container(runtime, record)
                with JobTimeline(job, runtime, time.monotonic(), record, control_image=IMAGE):
                    job.launch(runtime / IMAGE, cwd, env)
                    record["ownerPid"] = job.pid
                    job.wait_empty(timeout=10)
                    status = job.exit_status()
                    require(status is not None, "missing loader exit status")
                    record["exitCode"] = f"0x{status:08X}"
            finally:
                if job.members():
                    job.terminate()
                record["remainingAfterCleanup"] = sorted(job.members())
        record["postHashes"] = {name: file_digest(runtime / name) for name in hashes}
        require(record["postHashes"] == hashes, "modified code after loader control")
    record["cleaned"] = not os.path.lexists(root)


def verify_timeline(item: dict) -> None:
    timeline = item.get("jobTimeline", {})
    entries = timeline.get("processes", [])
    require(len(entries) == 2 and not timeline.get("readerError") and not timeline.get("truncated")
            and not timeline.get("unmatchedExits"), "incomplete control process census")
    owners = [entry for entry in entries if entry.get("pid") == item.get("ownerPid")]
    children = [entry for entry in entries if entry.get("pid") != item.get("ownerPid")]
    require(len(owners) == len(children) == 1 and owners[0].get("appContainer") is False
            and all(entry.get("pid") and entry.get("role") == "loader-control"
                    and entry.get("exitCode") == int(item["exitCode"], 16) for entry in entries),
            "unexpected control process identity or status")
    child = children[0]
    lpac = item["mode"] == "lpac"
    require(child.get("appContainer") is True and child.get("integrityRid") == 4096
            and child.get("expectedContainer") is True and child.get("containerSid") == item["expectedNetworkSid"]
            and child.get("lpac") is lpac and child.get("packageAccess") == {
                "allApplications": not lpac, "restrictedApplications": True, "lpac": lpac,
            } and not child.get("lpacProbeError"), "loader sandbox mismatch")
    require(child.get("primaryRx") == {".": item["directoryRx"], **item["fileRx"]},
            "loader primary token access mismatch")
    # The inert control uses CreateProcess with a package attribute and
    # never assigns a thread token. Require a real sample before its exit.
    thread = child.get("startupThread")
    times = [child.get("firstMs"), child.get("sampleMs"),
             thread.get("ms") if isinstance(thread, dict) else None, child.get("exitMs")]
    require(isinstance(thread, dict) and set(thread) == {"state", "ms"}
            and thread["state"] == "no-thread-token"
            and all(type(t) in (float, int) and 0 <= t < float("inf") for t in times)
            and times == sorted(times), "unverified loader thread sample")


def verify_controls(hashes: dict[str, str], runs: list[dict]) -> None:
    validate_hashes(hashes)
    require([(item.get("mode"), item.get("access")) for item in runs]
            == [(mode, access) for mode in MODES for access in ACCESS], "incomplete loader matrix")
    require(len({item.get("expectedNetworkSid") for item in runs}) == len(runs), "reused package identity")
    empty = {"registered": False, "folder": False}
    for item in runs:
        lifecycle = item.get("appContainerLifecycle", {})
        require(item.get("cleaned") is True and item.get("remainingAfterCleanup") == []
                and item.get("createResult") == "0x00000000" and lifecycle.get("restored") is True
                and lifecycle.get("before") == lifecycle.get("afterCleanup") == empty
                and lifecycle.get("afterExit") == {"registered": True, "folder": True}
                and lifecycle.get("removeResult") == "0x00000000", "loader cleanup failed")
        require(re.fullmatch(r"S-1-15-2(?:-\d+){7}", item.get("expectedNetworkSid", ""))
                and item.get("directoryRx") is (item["access"] != "no-tree")
                and item.get("postHashes") == hashes and item.get("fileRx")
                == {name: name in ACCESS[item["access"]] for name in (IMAGE, MARKER)},
                "unverified loader identity, content or permissions")
        # The parent forwards the child's Windows status. A CreateProcess
        # failure has a separate 0x72 prefix and never qualifies here.
        require(item.get("exitCode") == STATUS[item["access"]], "unexpected loader result")
        verify_timeline(item)


def run(hashes: dict[str, str]) -> Path:
    require(sys.platform == "win32" and platform.machine().lower() == "amd64", "Windows x64 required")
    validate_hashes(hashes)
    report = WORK / ("loader-" + secrets.token_hex(8) + ".json")
    inputs = [*sorted((PROJECT / "loader").glob("*")), Path(__file__),
              *(PROJECT / name for name in ("network_sandbox.py", "network_profile.py", "win_process.py",
                                            "engine.py", "package_qa.py", "job_timeline.py", "candidate.py",
                                            "sandbox_access.py", "startup_access.py"))]
    receipt = {"windows": platform.win32_ver(), "images": hashes, "passed": False,
               "sources": {item.name: file_digest(item) for item in inputs if item.is_file()}, "runs": []}
    print("Report", report, flush=True)
    try:
        for mode in MODES:
            for access in ACCESS:
                current = {}
                receipt["runs"].append(current)
                execute(hashes, mode, access, current)
                print(mode, access, current["exitCode"], flush=True)
        verify_controls(hashes, receipt["runs"])
        receipt["passed"] = True
    finally:
        with report.open("x", encoding="utf8") as stream:
            json.dump(receipt, stream, sort_keys=True, indent=2)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control_sha256")
    parser.add_argument("marker_sha256")
    args = parser.parse_args()
    run({IMAGE: args.control_sha256, MARKER: args.marker_sha256})
