"""Keep negative startup observations even when a later process replaces a role."""
from __future__ import annotations

import os
import signal
from pathlib import Path

from control_channels import INTERNAL, second_pair
from role_namespaces import Membership
from sandbox_observer import identity, processes, read_arguments, require


def exit_hint(raw: bytes, pid: int, started: int, parent: int) -> str:
    """Decode a nonzero Linux wait word only for an exact, unreaped zombie.

    /proc/PID/stat field 52 may be zeroed by the kernel. A missing value
    is inconclusive, never an indication of clean shutdown. Do not export
    raw status words, process names or arbitrary process return values.
    """
    if not raw.startswith(str(pid).encode("ascii") + b" (") or b") " not in raw:
        return "unknown"
    fields = raw.rsplit(b") ", 1)[-1].split()
    if (len(fields) != 50 or fields[0] != b"Z" or fields[1] != str(parent).encode("ascii")
            or fields[19] != str(started).encode("ascii") or not fields[49].isdigit()):
        return "unknown"
    word = int(fields[49])
    if not 0 < word <= 0xffff:
        return "unknown"
    if os.WIFEXITED(word) and not word & 0xff:
        code = os.WEXITSTATUS(word)
        return {4: "exit-4", 5: "exit-5"}.get(code, "exit-other")
    if not os.WIFSIGNALED(word) or word > 0xff:
        return "unknown"
    cause = os.WTERMSIG(word)
    if not 1 <= cause < signal.NSIG:
        return "unknown"
    return {signal.SIGTRAP: "trap", signal.SIGSYS: "sys", signal.SIGABRT: "abrt",
            signal.SIGSEGV: "segv", signal.SIGKILL: "kill"}.get(cause, "other-signal")


def descendant_exit(pid: int, started: int, parent: int) -> str:
    # Only descendants already enumerated in this run's private /proc.
    try:
        entry = Path("/proc") / str(pid)
        hint = exit_hint((entry / "stat").read_bytes(), pid, started, parent)
        if identity(entry) == (started, parent, "Z"):
            return hint
    except (OSError, IndexError, ValueError):
        pass
    return "unknown"


def termination(pid: int, row: tuple[int, int, str]) -> dict | None:
    """Inspect only our exact unreaped child. Leave collection to shutdown."""
    if row[1:] != (os.getpid(), "Z"):
        return None
    entry = Path("/proc") / str(pid)
    try:
        fd = os.pidfd_open(pid)
        try:
            if identity(entry) != row:
                return None
            info = os.waitid(os.P_PIDFD, fd, os.WEXITED | os.WNOHANG | os.WNOWAIT)
            if not info or info.si_pid != pid or identity(entry) != row:
                return None
            kind = {os.CLD_EXITED: "exit", os.CLD_KILLED: "signal", os.CLD_DUMPED: "core"}.get(info.si_code)
            return {"kind": kind, "value": info.si_status} if kind else None
        finally:
            os.close(fd)
    except (OSError, ValueError, IndexError):
        return None


# /proc/pid/stat fields 11, 13, 16 and 17. A process born for this run
# starts with no waited-for children. Linux retains their cumulative
# accounting even if their entire lifetimes fell between procfs polls.
CHILD_USAGE = {"minorFaults": 8, "majorFaults": 10, "userTicks": 13, "systemTicks": 14}


def child_usage(entry: Path, started: int, parent: int) -> dict[str, int]:
    raw = (entry / "stat").read_bytes()
    require(raw.startswith(entry.name.encode("ascii") + b" ("), "unexpected-stat-owner")
    # comm may contain whitespace, newlines and closing parentheses.
    fields = raw.rsplit(b")", 1)[1].split()
    require((int(fields[19]), int(fields[1])) == (started, parent)
            and fields[0] not in (b"Z", b"X"), "changed-stat-owner")
    usage = {name: int(fields[index]) for name, index in CHILD_USAGE.items()}
    require(all(value >= 0 for value in usage.values()), "invalid-child-usage")
    return usage


def no_child_usage(usage) -> bool:
    # Zero is not positive coverage. A very short-lived child may accrue no
    # ticks or faults. The launch counts and full OS samples still apply.
    return (type(usage) is dict and usage.keys() == CHILD_USAGE.keys()
            and all(type(v) is int and v == 0 for v in usage.values()))


class History:
    """Supplement final role samples with a bounded, redacted Linux process census.

    A procfs poll cannot see every short-lived process. It can reject a
    previously observed failure or replacement that later samples would miss.
    It cannot turn a partial observation into a G-CEF-01 pass.
    """

    def __init__(self, clock, primary: dict[str, str] | None = None):
        self.clock = clock
        self.observed = {}
        self.namespaces = Membership()
        self.snapshots = 0
        self.failures = set()
        self.channels = dict(primary or {})
        self.greatest_gap = 0
        self.last = clock.elapsed()
        self.last_roles = None

    def sample(self, table=None):
        table = processes() if table is None else table
        now = self.clock.elapsed()
        self.greatest_gap = max(self.greatest_gap, now - self.last)
        self.last = now
        self.snapshots += 1
        require(len(table) <= 128 and len(self.observed) <= 256, "process-limit")
        for pid, (started, parent, state) in table.items():
            key = (pid, started)
            if key not in self.observed:
                self.observed[key] = dict(pid=pid, start=started, firstMs=now, parent=parent)
            item = self.observed[key]
            item["lastMs"] = now
            item["lastSample"] = self.snapshots
            if parent != item["parent"]:
                self.failures.add("reparented")
            if state in ("Z", "X"):
                self.failures.add("exited-before-release")
                observation = item.setdefault("exit", {"phase": state, "parent": parent, "atMs": now})
                if state == "Z" and "kernelHint" not in observation:
                    observation["kernelHint"] = descendant_exit(pid, started, parent)
                if "result" not in observation:
                    result = termination(pid, (started, parent, state))
                    if result:
                        observation["result"] = result
                continue
            entry = Path("/proc") / str(pid)
            try:
                arguments = read_arguments(entry)
                usage = child_usage(entry, started, parent)
                if not no_child_usage(usage):
                    self.failures.add("reaped-before-release")
                previous = item.get("childUsage")
                if previous and any(usage[k] < previous[k] for k in CHILD_USAGE):
                    self.failures.add("child-accounting-regressed")
                item["childUsage"] = usage
                role = arguments["role"]
                service = arguments["serviceSandbox"]
                # argv is a hint. It never replaces executable or maps checks.
                item.update(roleHint=role, serviceHint=service,
                            argumentFormat=arguments["argumentFormat"],
                            argumentCount=arguments["argumentCount"])
                if role in ("unknown", "crashpad-handler"):
                    self.failures.add("unclassified-startup-role")
                if arguments["unsafeOption"]:
                    seen = set(item.get("unsafeSwitches", []))
                    item["unsafeSwitches"] = sorted(seen.union(arguments["unsafeSwitches"]))
                    self.failures.add("unsafe-option")
                if service in ("none", "unrecognized") or (role == "network" and service != "network"):
                    self.failures.add("unsafe-service")
            except (OSError, IndexError, ValueError):
                self.failures.add("startup-gap")

    def bind_control(self, topology: str, owner: int):
        """Track both ends of the second socket in the small-host layout.

        Read only the known QA descriptor name. No arguments, environment
        contents or socket identifiers are exported.
        """
        if topology == "direct":
            return
        table = processes()
        candidates = [pid for pid, (_, parent, _) in table.items() if parent == owner]
        if len(candidates) != 1:
            self.failures.add("second-channel-owner")
            return
        try:
            host = Path("/proc") / str(owner)
            browser = Path("/proc") / str(candidates[0])
            additional = second_pair(host, browser, self.channels)
            for entry in (host, browser):
                require(identity(entry)[:2] == table[int(entry.name)][:2], "changed-channel-owner")
            self.channels.update(additional)
        except (OSError, IndexError, ValueError, KeyError):
            self.failures.add("second-channel-unverified")

    def check_final(self, rows: list[dict]) -> list[str]:
        present = {(item["pid"], item["start"]) for item in rows}
        if self.observed.keys() - present:
            self.failures.add("absent-startup-identity")
        if any(self.observed.get(key, {}).get("lastSample") != self.snapshots for key in present):
            self.failures.add("missing-final-identity")
        current = sorted((r["pid"], r["start"], r["parent"], r["role"]) for r in rows)
        if self.last_roles is not None and current != self.last_roles:
            self.failures.add("role-churn")
        self.last_roles = current
        return sorted(self.failures)

    def receipt(self) -> dict:
        return {"snapshots": self.snapshots, "maxObservedGapMs": self.greatest_gap,
                "additionalSockets": len(INTERNAL.intersection(self.channels.values())),
                "processes": list(self.observed.values()),
                "blockers": sorted(self.failures), "continuousObservation": False}
