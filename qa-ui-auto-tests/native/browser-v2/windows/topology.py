"""Validate both QA process layouts against the live Windows Job and peer."""
from __future__ import annotations

from dataclasses import dataclass
import os
from pathlib import Path
import re

import psutil

from candidate import CLIENT, EXE, HOST, require
from win_process import Job, inspect_token


def host_receipt(job: Job, browser_pid: int, runtime: Path) -> dict:
    require(job.pid != browser_pid and {job.pid, browser_pid} <= job.members(),
            "missing supervised browser or small host")
    host = psutil.Process(job.pid)
    browser = psutil.Process(browser_pid)
    require(host.ppid() == os.getpid() and browser.ppid() == job.pid,
            "wrong comparison host ancestry")
    require(Path(host.exe()).resolve() == runtime / HOST
            and Path(browser.exe()).resolve() == runtime / EXE,
            "unexpected host or bootstrap path")
    require(len(host.cmdline()) == len(browser.cmdline()) == 1, "unexpected QA launch switches")
    require(not any(key.upper().startswith("TAOMNI_CEF_QA_") for key in host.environ()),
            "comparison host retained a private supervisor setting")
    images = {Path(item.path).name.lower() for item in host.memory_maps(grouped=True)}
    require(not images.intersection({CLIENT, "libcef.dll", "chrome_elf.dll"}),
            "the comparison host must not load the engine")
    return {"pid": job.pid, "parentPid": host.ppid(), "childPid": browser_pid,
            "separate": True, "rssBytes": host.memory_info().rss,
            "handles": host.num_handles(), **inspect_token(job.pid)}


@dataclass
class Topology:
    job: Job
    runtime: Path
    record: dict
    hosted: bool
    browser_pid: int | None = None

    def __post_init__(self):
        if not self.hosted:
            self.browser_pid = self.job.pid
        self.record["layout"] = "small-host" if self.hosted else "direct"

    def event(self, line: str, phase: str, seen: set[str]) -> bool:
        if not line.startswith("host-"):
            require(self.browser_pid is not None, "child event before host authentication")
            return False
        parsed = re.fullmatch(r"host-(child|exit|error) (0|[1-9]\d{0,9})", line)
        require(self.hosted and parsed, "unexpected supervisor receipt")
        kind, value = parsed.groups()
        number = int(value)
        require(number < 2**32, "invalid Windows host status")
        if kind == "error":
            self.record["hostError"] = number
            raise ValueError(f"small host failed with status {number}")
        if kind == "child":
            require(number and self.browser_pid is None and not seen and phase == "starting",
                    "unexpected host child")
            self.record["host"] = host_receipt(self.job, number, self.runtime)
            self.browser_pid = number
            self.record["browserPid"] = number
        else:
            self.record["childExitCode"] = number
            require(number == 0 and phase == "closing" and {"closed", "shutdown"} <= seen
                    and "host-exit 0" not in seen, "unexpected CEF child exit")
        return True

    def verify_exit(self, seen: set[str]) -> None:
        require(not self.hosted or "host-exit 0" in seen, "unconfirmed CEF child exit")
