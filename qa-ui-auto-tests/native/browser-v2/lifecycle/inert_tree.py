"""Windows-only inert process roles for the Job lifetime control.

The helpers use the base Python interpreter in isolated mode. They accept
no executable, arbitrary command, process ID, profile, pipe or network input.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import time
from unittest.mock import patch

HERE = Path(__file__).resolve()
sys.path.insert(0, str(HERE.parents[1] / "windows"))
from win_process import CREATE_NO_WINDOW, Job
from candidate import WORK, require

# A console interpreter creates a conhost.exe member per process even
# with CREATE_NO_WINDOW. Use the GUI interpreter for an exact inert roster.
PYTHON = (Path(sys.base_prefix) / "pythonw.exe").resolve(strict=True)
ROLES = ("supervisor", "owner", "leaf", "independent")
SCENARIOS = ("orderly", "stop", "owner-loss", "supervisor-loss")
LIMIT = 20


def command(role: str, mode: str) -> list[str]:
    require(role in ROLES and mode in SCENARIOS, "unknown control")
    return [str(PYTHON), "-I", "-S", "-B", str(HERE), role, mode]


def launch(job: Job, directory: Path, role: str, mode: str) -> None:
    require(directory.resolve().parent == WORK.resolve()
            and directory.name.startswith("job-lifetime-"), "private control directory required")
    # Supply only this fixed script to the interpreter. Keep the tested
    # launcher's original suspended creation, ownership check and resume.
    line = subprocess.list2cmdline(command(role, mode))
    env = {key: os.environ[key] for key in ("SYSTEMROOT", "WINDIR", "SYSTEMDRIVE")}
    env.update(TEMP=str(directory), TMP=str(directory))
    with patch("win_process.subprocess.list2cmdline", return_value=line) as encode:
        job.launch(PYTHON, directory, env)
    encode.assert_called_once_with([str(PYTHON)])


def write(name: str, payload: dict) -> None:
    tmp = Path(name + ".partial")
    with tmp.open("x", encoding="utf-8") as stream:
        json.dump(payload, stream)
    tmp.rename(name + ".json")


def await_file(path: Path, timeout: float = LIMIT) -> None:
    deadline = time.monotonic() + timeout
    while not path.is_file():
        require(time.monotonic() < deadline, "control synchronization timed out")
        time.sleep(0.01)


def run_owner(mode: str) -> None:
    # Descendants inherit the Windows Job. No handle duplication, breakaway
    # permission or second call to AssignProcessToJobObject is involved.
    leaf = subprocess.Popen(command("leaf", mode), close_fds=True, creationflags=CREATE_NO_WINDOW)
    await_file(Path("leaf.ready"))
    write("tree", {"owner": os.getpid(), "leaf": leaf.pid})
    await_file(Path("release"))
    if mode == "owner-loss":
        os._exit(71)
    if mode == "orderly":
        Path("leaf.exit").touch(exist_ok=False)
        require(leaf.wait(timeout=5) == 0, "leaf failed orderly close")
    else:
        # Only the supervisor's Job termination may stop this process.
        await_file(Path("never"))


def run_supervisor(mode: str) -> None:
    with Job() as inner:
        launch(inner, Path.cwd(), "owner", mode)
        await_file(Path("tree.json"))
        tree = json.loads(Path("tree.json").read_text("utf-8"))
        require(inner.pid == tree["owner"] and inner.members() == set(tree.values()),
                "unexpected initial inner job members")
        write("ready", {"supervisor": os.getpid(), **tree})
        await_file(Path("go"))
        if mode == "supervisor-loss":
            # Skip __exit__ entirely. Only the OS closing the private Job
            # handle can reclaim both live descendants in this scenario.
            os._exit(73)
        if mode == "stop":
            inner.terminate()
        else:
            Path("release").touch(exist_ok=False)
            deadline = time.monotonic() + 5
            while inner.exit_status() is None:
                require(time.monotonic() < deadline, "owner did not settle")
                time.sleep(0.01)
            if mode == "owner-loss":
                require(inner.exit_status() == 71, "owner failure not observed")
                require(inner.members() == {tree["leaf"]}, "expected one surviving descendant")
                inner.terminate()
        inner.wait_empty()
        write("finished", {"remaining": sorted(inner.members()), "ownerExit": inner.exit_status()})


def run(role: str, mode: str) -> None:
    root = Path.cwd()
    require(root.parent == WORK.resolve() and root.name.startswith("job-lifetime-"),
            "invalid working directory")
    require(sys.flags.isolated and sys.flags.no_site and Path(sys.executable).resolve() == PYTHON,
            "isolated base interpreter required")
    require(role in ROLES and mode in SCENARIOS, "unknown role")
    if role == "supervisor":
        run_supervisor(mode)
    elif role == "owner":
        run_owner(mode)
    else:
        Path(role + ".ready").touch(exist_ok=False)
        await_file(Path(role + ".exit"))


if __name__ == "__main__":
    try:
        run(*sys.argv[1:])
    except Exception as error:
        import traceback
        role = sys.argv[1]
        if role in ROLES and Path.cwd().parent == WORK.resolve() and Path.cwd().name.startswith("job-lifetime-"):
            write(role + ".error", {"class": type(error).__name__, "winerror": getattr(error, "winerror", None),
                                    "lines": [entry.lineno for entry in traceback.extract_tb(error.__traceback__)]})
        raise
