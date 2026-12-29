"""Exercise the Linux window observer with our own synthetic window, never an SDK."""
from __future__ import annotations

import ctypes as c
import os
import subprocess
import sys

from sandbox_observer import require
from x11_surface import FRAME, GREEN, HEADER, HEIGHT, I, L, P, U, WIDTH, W, sample, xlib


def run():
    lib = xlib()
    for name, result, args in (
        ("XCreateSimpleWindow", W, [P, W, I, I, U, U, U, W, W]),
        ("XChangeProperty", I, [P, W, W, W, I, I, P, I]),
        ("XDestroyWindow", I, [P, W]), ("XMapRaised", I, [P, W]), ("XSync", I, [P, I]),
    ):
        function = getattr(lib, name)
        function.argtypes, function.restype = args, result
    display = lib.XOpenDisplay(None)
    require(display, "selfcheck-display")
    try:
        # Keep a client connected across both checks. Xvfb resets on the
        # last disconnect, which can race the next XOpenDisplay.
        subprocess.run(["/usr/bin/xdpyinfo"], stdout=subprocess.DEVNULL, check=True, timeout=5)
        root = lib.XDefaultRootWindow(display)
        atom = lib.XInternAtom(display, b"_NET_WM_PID", 0)
        pid = L(os.getpid())

        def create():
            window = lib.XCreateSimpleWindow(display, root, 80, 80, WIDTH, HEIGHT, 0, 0, 0x12846f)
            lib.XChangeProperty(display, window, atom, 6, 32, 0, c.byref(pid), 1)
            lib.XMapRaised(display, window)
            lib.XSync(display, 0)
            return window

        def refuse(owner: int, reason: str):
            try:
                sample(owner)
            except ValueError as error:
                require(str(error) == reason, "unexpected-window-refusal")
                return
            raise ValueError("accepted-" + reason)

        xid = create()
        frame = sample(os.getpid())
        require(HEADER.unpack_from(frame) == (xid, 80, 80) and len(frame) == HEADER.size + FRAME,
                "unexpected-window-owner")
        require(frame[HEADER.size:] == GREEN * (WIDTH * HEIGHT), "unexpected-window-pixels")
        refuse(os.getpid() + 1, "foreign-window")
        other = create()
        refuse(os.getpid(), "no-unique-viewable-window")
        for item in (other, xid):
            lib.XDestroyWindow(display, item)
        lib.XSync(display, 0)
        refuse(os.getpid(), "no-unique-viewable-window")
    finally:
        lib.XCloseDisplay(display)
    print("X11 observer matched exact pixels and rejected wrong PID, ambiguity and closure.", flush=True)


if __name__ == "__main__":
    sys.exit(run())
