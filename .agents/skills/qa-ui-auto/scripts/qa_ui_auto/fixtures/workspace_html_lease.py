"""Order two genuine Linux workspace reads using one disposable HTML fixture."""
from __future__ import annotations

import json
import os
from pathlib import Path
import select
import stat
import subprocess
import sys
import time
from typing import Any


NAME = "Documents/page.html"
CASE = "TC-BV2-WORKSPACE-002"


def setup(ctx: Any):
    from . import workspace_language_files
    if (sys.platform != "linux" or ctx.case_id != CASE
            or (ctx.cfg.get("app") or {}).get("mode") != "native"):
        raise ValueError("workspace_html_lease requires the Linux native delayed-read case")
    workspace_language_files.setup(ctx)
    ctx.html_read_lease = Lease(ctx, workspace_language_files.FILES[NAME].encode("utf-8"))


def teardown(ctx: Any):
    lease = getattr(ctx, "html_read_lease", None)
    if lease:
        lease.close()


def statuses(session, start: int) -> list[str]:
    state = session.execute("return window.__taomniQaLanguageStartup?.observe() ?? null;")
    if not (isinstance(state, dict) and state.get("valid") is True
            and state.get("transport") == "tauri-fetch-callbacks"):
        raise ValueError("unavailable native IPC observations")
    reads = state["fileReads"]
    if (not isinstance(reads, list) or start > len(reads)
            or any(not isinstance(item, dict) or item.get("index") != index
                   or item.get("command") != "workspace_read_file"
                   or item.get("status") not in ("pending", "fulfilled")
                   for index, item in enumerate(reads))):
        raise ValueError("unexpected native file read")
    return [row["status"] for row in reads[start:]]


class Lease:
    def __init__(self, ctx, expected: bytes):
        base = Path(ctx.report_root).resolve() / "platform-workspaces"
        root = Path(ctx.values["platform_workspace_root"])
        self.path = root / NAME
        if (root.parent != base or not root.name.startswith(CASE + "-w")
                or self.path.resolve(strict=True) != self.path):
            raise ValueError("unexpected lease location")
        self.expected = expected
        self.child = None
        self.start = 0
        self.phase = "initial"
        self.inode = self.validate()

    def validate(self):
        info = self.path.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.getuid()
                or self.path.resolve(strict=True) != self.path
                or info.st_size != len(self.expected) or self.path.read_bytes() != self.expected):
            raise ValueError("expected the original single-link HTML fixture")
        return info

    def expect(self, message: bytes):
        stream = self.child.stdout
        if not select.select([stream], [], [], 8)[0] or stream.readline(32) != message + b"\n":
            raise ValueError("missing kernel file lease event: " + message.decode())

    def arm(self):
        fd = os.open(self.path, os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            if not os.path.samestat(self.inode, os.fstat(fd)):
                raise ValueError("HTML file replaced before hold")
            helper = Path(__file__).with_name("linux_lease_owner.py")
            self.child = subprocess.Popen(
                [sys.executable, "-I", "-B", str(helper), str(fd)], pass_fds=(fd,),
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
            )
        finally:
            os.close(fd)
        self.expect(b"armed")

    def release(self):
        self.child.stdin.write(b"release\n")
        self.expect(b"released")
        if self.child.wait(timeout=3) != 0:
            raise ValueError("HTML lease expired before release")
        self.close()
        if not os.path.samestat(self.inode, self.validate()):
            raise ValueError("HTML file replaced while held")

    def close(self):
        if self.child is not None:
            child, self.child = self.child, None
            try:
                child.stdin.close()
                child.wait(timeout=3)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=3)
            finally:
                child.stdout.close()

    def step(self, ctx, phase: str) -> str:
        if self.phase == "initial" and phase == "hold":
            prior = statuses(ctx.session, 0)
            if "pending" in prior:
                raise ValueError("another read already in progress")
            self.start = len(prior)
            self.arm()
            expected = []
        elif self.phase == "hold" and phase == "pending":
            self.expect(b"pending")
            expected = ["pending"]
        elif self.phase == "pending" and phase == "release":
            expected = ["pending", "fulfilled"]
        elif self.phase == "release" and phase == "settled":
            expected = ["fulfilled", "fulfilled"]
        else:
            raise ValueError("invalid Linux read sequence")
        actual = statuses(ctx.session, self.start)
        if actual != expected:
            raise ValueError(f"expected file reads {expected}, observed {actual}")
        if phase == "release":
            self.release()
            deadline = time.monotonic() + 10
            while True:
                finished = statuses(ctx.session, self.start)
                if finished == ["fulfilled", "fulfilled"]:
                    break
                if finished != expected or time.monotonic() >= deadline:
                    raise ValueError("missing original file callback after release")
                time.sleep(0.05)
        if phase == "settled" and not os.path.samestat(self.inode, self.validate()):
            raise ValueError("HTML source changed")
        self.phase = phase
        with (ctx.case_dir / "html-workspace-reads.jsonl").open("a", encoding="utf-8") as log:
            log.write(json.dumps(dict(phase=phase, statuses=actual)) + "\n")
        return f"{phase}: {len(actual)} observed native workspace reads"


def run(ctx, phase: Any):
    from ..steps import StepError
    lease = getattr(ctx.fixture_context, "html_read_lease", None)
    if not isinstance(lease, Lease):
        raise StepError("workspace_html_lease fixture missing")
    try:
        return lease.step(ctx, phase)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise StepError(f"linux_workspace_html_read: {error}") from error
