"""Observe only Taomni's toplevel. The CPU CEF child never gets a seat."""
from __future__ import annotations

from contextlib import contextmanager
from pathlib import Path
import re
import subprocess
import threading
import time

import nested_display
import owner_tree
import weston_build
import weston_monitor
from distribution import require

BACKENDS = ("xwayland", "wayland")
SCHEMA = "taomni-linux-cef-sdk-platform-v1"
MAX_AGE = 500_000_000


@contextmanager
def calibrate():
    with weston_build.optional_tools() as tools:
        require(tools is not None, "missing private compositor calibration")
        yield tools


def display_arguments(mode: str, args: list[str]) -> tuple[list[str], dict]:
    require(mode in BACKENDS and len(args) > 1, "missing private display")
    base = Path(args[1]).parents[1]
    require(base.parent == Path("/tmp") and re.fullmatch(r"taomni-nested-[a-z0-9_]+", base.name)
            and args == nested_display.bindings(base, mode), "unexpected desktop display")
    return list(args), {"GDK_BACKEND": "wayland" if mode == "wayland" else "x11",
                        "XDG_SESSION_TYPE": "wayland", "WEBKIT_DISABLE_DMABUF_RENDERER": "1",
                        "LIBGL_ALWAYS_SOFTWARE": "1"}


def sample(frame: dict, pid: int, local: int, start: int, now: int) -> dict:
    require((frame["pid"], frame["local"], frame["start"]) == (pid, local, start)
            and frame["roots"] == frame["main"] == frame["outputs"] == 1 and frame["object"] > 0
            and 800 <= frame["width"] == frame["bufferWidth"] <= 1440
            and 500 <= frame["height"] == frame["bufferHeight"] <= 900
            and 0 <= now - frame["monotonicNs"] < MAX_AGE, "invalid desktop toplevel")
    return {key: frame[key] for key in ("seq", "monotonicNs", "object", "width", "height")}


class Seat:
    """Keep one recent mapped main surface, no desktop pixels or user data."""

    def __init__(self, mode, bindings, display, monitor):
        self.backend, self.args, self.display, self.monitor = mode, bindings, display, monitor
        self.done = threading.Event()
        self.condition = threading.Condition()
        self.last = self.worker = self.owner = None
        self.points = []
        self.failed = False

    def bindings(self):
        return display_arguments(self.backend, self.args)

    def start(self, root: int):
        require(self.worker is None and root > 1 and (self.monitor is None) == (self.backend == "xwayland"),
                "unexpected observer")
        if self.monitor:
            self.worker = threading.Thread(target=self.collect, args=(root,), daemon=True)
            self.worker.start()

    def collect(self, root: int):
        monitor = self.monitor
        try:
            while not self.done.is_set():
                try:
                    row = weston_monitor.receive(monitor.connection, monitor.record["compositorPid"],
                                                 root, monitor.image)
                except TimeoutError:
                    continue
                if not row["main"]:
                    continue
                point = {k: row[k] for k in ("pid", "local", "start", "monotonicNs", *weston_monitor.FIELDS)}
                with self.condition:
                    require(point["seq"] > monitor.record["readySeq"] and (
                        self.last is None or (point["seq"] > self.last["seq"]
                                              and point["monotonicNs"] > self.last["monotonicNs"])),
                            "repeated desktop observation")
                    self.last = point
                    self.condition.notify_all()
        except Exception:
            with self.condition:
                self.failed = True
                self.condition.notify_all()

    def stop(self):
        self.done.set()
        if self.worker is not None:
            self.worker.join(timeout=3)
            require(not self.worker.is_alive(), "compositor observer stuck")

    def x_output(self, tool, *args):
        require(tool in ("xwininfo", "xprop") and self.backend == "xwayland", "unexpected X client")
        return subprocess.check_output(
            [*nested_display.CLIENT_BASE, "--cap-drop", "ALL", *self.bindings()[0], "--chdir", "/",
             "/usr/bin/" + tool, *args], timeout=3, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
            encoding="utf-8", errors="replace", stderr=subprocess.DEVNULL)

    def window(self, pid: int) -> dict | None:
        start = owner_tree.identity(owner_tree.PROC / str(pid))[0]
        local = owner_tree.inner(pid)[-1]
        owner = dict(pid=pid, local=local, start=start)
        require((self.owner is None or owner == self.owner) and len(self.points) < 3, "changed desktop")
        if self.backend == "xwayland":
            view = owner_tree.x_window(local, self.x_output)
            if view is None:
                return None
            point = dict(monotonicNs=time.monotonic_ns(), width=view["width"], height=view["height"])
        else:
            # Require an observation made after this particular lifecycle milestone.
            since = time.monotonic_ns()
            with self.condition:
                ready = self.condition.wait_for(
                    lambda: self.failed or (self.last and self.last["monotonicNs"] > since), timeout=2)
                require(not self.failed, "lost compositor observer")
                if not ready:
                    return None
                point = sample(self.last, pid, local, start, time.monotonic_ns())
            require(not self.points or point["object"] == self.points[0]["object"], "changed toplevel")
            view = dict(width=point["width"], height=point["height"], ownerMatched=True, viewable=True)
        self.points.append(point)
        self.owner = owner
        return view

    def report(self):
        self.stop()
        require(not self.failed and len(self.points) == 3 and self.owner is not None, "incomplete desktop checks")
        report = dict(display=self.display, owner=self.owner, points=self.points)
        if self.monitor is not None:
            report["observer"] = {k: self.monitor.record[k] for k in (
                "tool", "compositorPid", "compositorStart", "readySeq")}
        return report


@contextmanager
def observe(mode: str, target: Path, tools):
    with (weston_build.observer(tools if mode == "wayland" else None, target) as monitor,
          nested_display.isolated_display(mode, monitor) as (bindings, display)):
        handle = Seat(mode, bindings, display, monitor)
        try:
            yield handle
        finally:
            handle.stop()
