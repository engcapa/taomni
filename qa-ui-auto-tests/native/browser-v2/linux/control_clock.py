"""Deadline and event accounting for the offline Linux gate, in monotonic time."""
from __future__ import annotations

import time

import launch_evidence

from sandbox_observer import require


# Same diagnostic limits as the Windows control. These are not product budgets.
CONTROL_MS = 25_000
HEARTBEAT_MS = 3_000


class Clock:
    def __init__(self, report: dict):
        self.start = time.monotonic_ns()
        self.deadline = self.start + CONTROL_MS * 1_000_000
        self.report = report
        self.pending = None
        report.update(timeline=[], heartbeatMs=[], launchCounts=[], requestGuards=[], pongs=0, fixtureReleased=False,
                      controlLimitMs=CONTROL_MS, heartbeatLimitMs=HEARTBEAT_MS)

    def elapsed(self, now: int | None = None) -> float:
        return ((time.monotonic_ns() if now is None else now) - self.start) / 1_000_000

    def check(self, *, written: str | None = None) -> int:
        now = time.monotonic_ns()
        error = None
        if now >= self.deadline:
            error = "control-deadline"
        elif self.pending is not None and now - self.pending >= HEARTBEAT_MS * 1_000_000:
            error = "heartbeat-deadline"
        if error:
            if written is not None:
                self.report["lateCommand"] = {"event": written, "ms": self.elapsed(now)}
            raise ValueError(error)
        return now

    def remaining(self) -> float:
        now = self.check()
        deadline = self.deadline
        if self.pending is not None:
            deadline = min(deadline, self.pending + HEARTBEAT_MS * 1_000_000)
        return (deadline - now) / 1_000_000_000

    def mark(self, event: str):
        now = self.check()
        self.report["events"].append(event)
        self.report["timeline"].append({"event": event, "ms": self.elapsed(now)})

    def send(self, link, command: str):
        require(command in ("ping", "fixture", "close") and self.pending is None,
                "outstanding-heartbeat")
        before = self.check()
        link.send(command)
        if command == "fixture":
            # Keep a completed, late write visible even if the next check fails.
            self.report["fixtureReleased"] = True
        if command == "ping":
            self.pending = before
        self.check(written=command)

    def heartbeat(self, link):
        self.send(link, "ping")
        response = link.receive(self.remaining())
        now = self.check()
        counts = self.report["launchCounts"]
        counts.append(launch_evidence.observe(response, counts))
        self.report["requestGuards"].append(response.endswith("g"))
        self.report["heartbeatMs"].append((now - self.pending) / 1_000_000)
        self.pending = None
        self.report["pongs"] += 1
