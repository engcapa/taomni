"""Startup options for non-interactive QA console tools, not GUI or PTY targets."""
import os
import subprocess
import sys
from typing import TypedDict


class ConsoleOptions(TypedDict, total=False):
    creationflags: int
    stdout: int
    stderr: int


def console_kwargs(*, creationflags: int = 0) -> ConsoleOptions:
    """Prevent a Windows console flash without changing the caller's standard streams."""
    if sys.platform != "win32":
        return {}
    # Windows silently ignores CREATE_NO_WINDOW with either of these flags.
    if creationflags & (subprocess.CREATE_NEW_CONSOLE | subprocess.DETACHED_PROCESS):
        raise ValueError("Conflicting console creation flags for a background helper")
    return {"creationflags": creationflags | subprocess.CREATE_NO_WINDOW}


def logged_console_kwargs() -> ConsoleOptions:
    """For CLI tools whose output belongs in the parent's terminal or build log."""
    if sys.platform != "win32" or os.isatty(1) or os.isatty(2):
        # A real terminal must stay attached for its existing handles to work.
        return {}
    # CREATE_NO_WINDOW alone can discard both inherited log handles. Pass
    # redirected streams explicitly, without making other handles inheritable.
    return {**console_kwargs(),
            "stdout": 1 if sys.stdout is not None else subprocess.DEVNULL,
            "stderr": 2 if sys.stderr is not None else subprocess.DEVNULL}
