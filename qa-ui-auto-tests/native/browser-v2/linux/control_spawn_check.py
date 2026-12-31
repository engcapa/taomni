"""Inert parent-loss controls, in offline.check_harness only. No CEF or SDK mount."""
from __future__ import annotations

import ctypes
import os
from pathlib import Path
import select
import signal
import subprocess

from control_spawn import entry_guard
from control_targets import terminate
from sandbox_observer import RUNTIME, loopback_only, processes, require


# Report readiness from the *new* image, without re-registering the signal.
AFTER_EXEC = """
import ctypes, os, signal, sys
current = ctypes.c_int()
if (ctypes.CDLL(None).prctl(2, ctypes.byref(current), 0, 0, 0) != 0
        or current.value != signal.SIGKILL or os.getppid() != int(sys.argv[1])):
    os._exit(125)
os.write(1, b'E')
os.read(0, 1)
os._exit(124)
"""


def controller(read_fd: int, ready_fd: int, phase: bytes):
    try:
        guard = entry_guard()

        def before_exec():
            guard()
            os.write(1, b'F')
            os.read(0, 1)
            os._exit(124)

        entry = subprocess.Popen(
            ["/usr/bin/python3", "-I", "-S", "-B", "-c", AFTER_EXEC, str(os.getpid())],
            env={}, stdin=read_fd, stdout=ready_fd, stderr=subprocess.DEVNULL,
            close_fds=True, start_new_session=True,
            preexec_fn=before_exec if phase == b'F' else guard,
        )
        entry.wait(timeout=15)
    finally:
        os._exit(126)


def early_loss(sentinel: int, birth: int, phase: bytes):
    from control_loss import get_processes, wait_for_exit

    require(not get_processes(sentinel, birth), "unexpected-early-children")
    reader, release = os.pipe2(os.O_CLOEXEC)
    ready, writer = os.pipe2(os.O_CLOEXEC)
    supervisor = os.fork()
    if supervisor == 0:
        os.close(release)
        os.close(ready)
        controller(reader, writer, phase)
    os.close(reader)
    os.close(writer)
    try:
        require(select.select([ready], [], [], 8)[0] and os.read(ready, 1) == phase,
                "entry-not-protected")
        table = get_processes(sentinel, birth)
        owned = [pid for pid, (_, parent, _) in table.items() if parent == supervisor]
        require(len(table) == 2 and table[supervisor][1] == os.getpid() and len(owned) == 1,
                "unexpected-early-owner")
        # Keep the release writer open until after waitpid. No HUP or EOF can
        # substitute for the kernel's signal, even in the pre-exec control.
        terminate(supervisor, table[supervisor][:2])
        statuses, residue = wait_for_exit(sentinel, birth, 4)
        require(not residue and statuses == {supervisor: -signal.SIGKILL, owned[0]: -signal.SIGKILL},
                "early-entry-survived")
    finally:
        os.close(release)
        os.close(ready)


def check(sentinel: int, birth: int):
    require(loopback_only() and not Path(RUNTIME).exists() and set(processes()) == {sentinel},
            "not-inert")
    require(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "needs-subreaper")
    for phase in (b'F', b'E'):
        early_loss(sentinel, birth, phase)
    print("Parent loss reaped the protected entry before and after exec.", flush=True)
