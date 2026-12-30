"""Keep negative startup observations even when a later process replaces a role."""
from __future__ import annotations

import os
from pathlib import Path

from sandbox_observer import identity, processes, read_arguments, require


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


class History:
    """Supplement final role samples with a bounded, redacted Linux process census.

    A procfs poll cannot see every short-lived process. It can reject a
    previously observed failure or replacement that later samples would miss.
    It cannot turn a partial observation into a G-CEF-01 pass.
    """

    def __init__(self, clock):
        self.clock = clock
        self.observed = {}
        self.snapshots = 0
        self.failures = set()
        self.channels = set()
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
            if parent != item["parent"]:
                self.failures.add("reparented")
            if state in ("Z", "X"):
                self.failures.add("exited-before-release")
                observation = item.setdefault("exit", {"phase": state, "parent": parent, "atMs": now})
                if "result" not in observation:
                    result = termination(pid, (started, parent, state))
                    if result:
                        observation["result"] = result
                continue
            entry = Path("/proc") / str(pid)
            try:
                arguments = read_arguments(entry)
                require(identity(entry)[:2] == (started, parent), "pid-replaced")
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
            links = {os.readlink(fd) for fd in (host / "fd").iterdir()}
            host_channels = {link for link in links if link.startswith("socket:[")}
            require(len(host_channels) == 2, "second-channel-count")
            names = (browser / "environ").read_bytes().split(b"\0")
            known = [v.split(b"=", 1)[1] for v in names if v.startswith(b"TAOMNI_CEF_QA_CHANNEL=")]
            require(len(known) == 1 and known[0].isdigit() and 3 <= int(known[0]) < 4096,
                    "second-channel-handle")
            client = os.readlink(browser / "fd" / str(int(known[0])))
            require(client.startswith("socket:[") and client not in host_channels, "second-channel-socket")
            for entry in (host, browser):
                require(identity(entry)[:2] == table[int(entry.name)][:2], "changed-channel-owner")
            self.channels.update((*host_channels, client))
        except (OSError, IndexError, ValueError, KeyError):
            self.failures.add("second-channel-unverified")

    def check_final(self, rows: list[dict]) -> list[str]:
        present = {(item["pid"], item["start"]) for item in rows}
        if self.observed.keys() - present:
            self.failures.add("absent-startup-identity")
        current = sorted((r["pid"], r["start"], r["parent"], r["role"]) for r in rows)
        if self.last_roles is not None and current != self.last_roles:
            self.failures.add("role-churn")
        self.last_roles = current
        return sorted(self.failures)

    def receipt(self) -> dict:
        return {"snapshots": self.snapshots, "maxObservedGapMs": self.greatest_gap,
                "additionalSockets": len(self.channels), "processes": list(self.observed.values()),
                "blockers": sorted(self.failures), "continuousObservation": False}
