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


def stopped_group(entry: Path, expected: tuple[int, int]) -> int | None:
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
    return len(snapshots[0]) if snapshots[0] == snapshots[1] else None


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
