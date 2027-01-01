"""Target a verified child in the offline test namespace using its kernel handle."""
from __future__ import annotations

import os
from pathlib import Path
import signal
import time

from control_scenarios import MAX_THREADS
from sandbox_observer import identity, require


def terminate(pid: int, expected: tuple[int, int]):
    descriptor = os.pidfd_open(pid)
    try:
        require(identity(Path("/proc") / str(pid))[:2] == expected, "replaced-target")
        signal.pidfd_send_signal(descriptor, signal.SIGKILL)
    finally:
        os.close(descriptor)


def stopped_threads(entry: Path, expected: tuple[int, int]) -> dict[int, int] | None:
    """Prove a group stop, including workers that could still handle socket EOF."""
    snapshots = []
    for _ in range(2):
        started, parent, phase = identity(entry)
        require((started, parent) == expected, "changed-target")
        if phase != "T":
            return None
        threads = {}
        for task in (entry / "task").iterdir():
            require(task.name.isdecimal() and len(threads) < MAX_THREADS, "unexpected-task-list")
            try:
                birth, owner, state = identity(task)
            except (FileNotFoundError, ProcessLookupError):
                return None
            if owner != parent or state != "T":
                return None
            threads[int(task.name)] = birth
        if threads.get(int(entry.name)) != started:
            return None
        snapshots.append(threads)
    return snapshots[0] if snapshots[0] == snapshots[1] else None


def stopped_group(entry: Path, expected: tuple[int, int]) -> int | None:
    snapshot = stopped_threads(entry, expected)
    return len(snapshot) if snapshot else None


def desktop_descriptors(entry: Path, expected: tuple[int, int], channels: dict, progress: dict) -> dict:
    """Snapshot a known blank-only browser between heartbeats.

    A concurrent close between readdir and readlink is a real observation
    gap. Do not skip that entry or replace a failed sample by a later one.
    Group-stop this exact process only while walking its fd table. These
    samples are permanently ineligible for launch or performance evidence.
    """
    from control_channels import collect
    from sandbox_observer import CLIENT

    progress["stage"] = "desktop-target"
    pid = int(entry.name)
    require(pid > 1 and expected[1] > 1 and pid != os.getpid(), "not a desktop target")
    descriptor = os.pidfd_open(pid)
    try:
        before = identity(entry)
        require(before[:2] == expected and before[2] in ("R", "S", "D")
                and os.readlink(entry / "exe") == CLIENT
                and (entry / "exe").samefile(CLIENT)
                and identity(entry)[:2] == expected, "wrong desktop target")
        start = time.monotonic_ns()
        deadline = start + 500_000_000
        progress["stage"] = "desktop-stop"
        signal.pidfd_send_signal(descriptor, signal.SIGSTOP)
        try:
            workers = stopped_threads(entry, expected)
            while workers is None and time.monotonic_ns() < deadline:
                time.sleep(0.001)
                workers = stopped_threads(entry, expected)
            require(workers and time.monotonic_ns() < deadline, "incomplete group stop")
            progress["stage"] = "desktop-descriptors"
            result = collect(entry, channels)
            progress["stage"] = "desktop-workers"
            require(stopped_threads(entry, expected) == workers, "changed stopped threads")
        finally:
            signal.pidfd_send_signal(descriptor, signal.SIGCONT)
        progress["stage"] = "desktop-resume"
        while time.monotonic_ns() < deadline:
            launched, parent, state = identity(entry)
            require((launched, parent) == expected, "changed resumed browser")
            if state in ("R", "S", "D"):
                elapsed = time.monotonic_ns() - start
                require(0 < elapsed < 500_000_000, "desktop observation timeout")
                return dict(result, desktopHold={"threads": len(workers), "durationNs": elapsed})
            time.sleep(0.001)
        raise ValueError("desktop browser did not resume")
    finally:
        os.close(descriptor)


def pause_entry(pid: int, expected: tuple[int, int], *, group: bool = False) -> int:
    descriptor = os.pidfd_open(pid)
    try:
        entry = Path("/proc") / str(pid)
        require(identity(entry)[:2] == expected, "replaced-target")
        signal.pidfd_send_signal(descriptor, signal.SIGSTOP)
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            started, parent, phase = identity(entry)
            require((started, parent) == expected, "changed-target")
            if phase == "T":
                if not group:
                    return 1
                count = stopped_group(entry, expected)
                if count is not None:
                    return count
            time.sleep(0.01)
        raise ValueError("entry-did-not-pause")
    finally:
        os.close(descriptor)
