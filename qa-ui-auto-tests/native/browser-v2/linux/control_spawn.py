"""Set parent-death protection before the offline Linux QA entry loads any library."""
from __future__ import annotations

import ctypes
import os
import signal
import threading


PR_SET_PDEATHSIG = 1
PR_GET_PDEATHSIG = 2


def entry_guard():
    # Python's preexec_fn is unsafe in a threaded launcher. Both the ordinary
    # controller and the loss controller run alone in dedicated processes.
    # Check kernel tasks too, since native threads need not appear in threading.
    owner = os.getpid()
    if (owner <= 1 or threading.get_native_id() != owner
            or os.listdir("/proc/self/task") != [str(owner)]):
        raise ValueError("requires-single-threaded-owner")

    prctl = ctypes.CDLL(None).prctl
    prctl.restype = ctypes.c_int
    current = ctypes.c_int()
    result = ctypes.byref(current)
    expected = int(signal.SIGKILL)

    def protect():
        # A parent lost before SET will not deliver the signal retroactively.
        # Check both sides of registration against the PID captured before fork.
        if (os.getppid() != owner
                or prctl(PR_SET_PDEATHSIG, expected, 0, 0, 0) != 0
                or prctl(PR_GET_PDEATHSIG, result, 0, 0, 0) != 0
                or current.value != expected or os.getppid() != owner):
            os._exit(125)

    return protect
