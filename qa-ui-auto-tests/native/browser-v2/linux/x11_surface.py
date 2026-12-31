"""Bounded Xvfb witness for the isolated, fixed 800 by 500 QA window only."""
from __future__ import annotations

import ctypes as c
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import sys
import zlib

from sandbox_observer import loopback_only, require


WIDTH, HEIGHT = 800, 500
FRAME = WIDTH * HEIGHT * 3
HEADER = struct.Struct(">III")
GREEN = b"\x12\x84\x6f"
WHITE = b"\xff\xff\xff"
STATE = Path("/run/taomni-cef-qa")
I, U, L, W, P = c.c_int, c.c_uint, c.c_long, c.c_ulong, c.c_void_p


class WindowAttributes(c.Structure):
    # Xlib.h XWindowAttributes, Linux x86-64.
    _fields_ = ([(key, I) for key in ("x", "y", "width", "height", "border", "depth")]
                + [("visual", P), ("root", W), ("kind", I), ("gravity", I), ("winGravity", I),
                   ("backing", I), ("planes", W), ("pixel", W), ("save", I), ("color", W),
                   ("installed", I), ("state", I), ("all", L), ("mine", L), ("ignore", L),
                   ("override", I), ("screen", P)])


class ImageHeader(c.Structure):
    _fields_ = ([(key, I) for key in ("width", "height", "offset", "format")] + [("data", P)]
                + [(key, I) for key in ("order", "unit", "bitOrder", "pad", "depth", "stride", "bits")]
                + [("red", W), ("green", W), ("blue", W)])


def xlib():
    lib = c.CDLL("libX11.so.6")
    for name, result, args in (
        ("XOpenDisplay", P, [c.c_char_p]), ("XCloseDisplay", I, [P]), ("XFree", I, [P]),
        ("XDefaultRootWindow", W, [P]), ("XQueryTree", I, [P, W, P, P, P, P]),
        ("XGetWindowAttributes", I, [P, W, P]), ("XInternAtom", W, [P, c.c_char_p, I]),
        ("XGetWindowProperty", I, [P, W, W, L, L, I, W, P, P, P, P, P]),
        ("XGetImage", c.POINTER(ImageHeader), [P, W, I, I, U, U, W, I]),
        ("XDestroyImage", I, [c.POINTER(ImageHeader)]),
    ):
        func = getattr(lib, name)
        func.argtypes, func.restype = args, result
    return lib


def unique_window(lib, display, root):
    parent, target, count = W(), W(), U()
    entries = c.POINTER(W)()
    require(lib.XQueryTree(display, root, c.byref(target), c.byref(parent),
                           c.byref(entries), c.byref(count)), "window-tree")
    found = []
    try:
        require(count.value <= 256, "unexpected-window-count")
        for index in range(count.value):
            window = entries[index]
            info = WindowAttributes()
            require(lib.XGetWindowAttributes(display, window, c.byref(info)), "window-attributes")
            if info.state == 2 and info.kind == 1 and (info.width, info.height) == (WIDTH, HEIGHT):
                found.append((window, info.x, info.y))
    finally:
        if entries:
            lib.XFree(entries)
    require(len(found) == 1, "no-unique-viewable-window")
    return found[0]


def owner_pid(lib, display, window):
    atom = lib.XInternAtom(display, b"_NET_WM_PID", 1)
    require(atom, "missing-window-owner")
    kind, fmt, count, tail, data = W(), I(), W(), W(), c.POINTER(W)()
    status = lib.XGetWindowProperty(display, window, atom, 0, 1, 0, 6, c.byref(kind),
                                    c.byref(fmt), c.byref(count), c.byref(tail), c.byref(data))
    try:
        require(status == 0 and kind.value == 6 and fmt.value == 32 and count.value == 1
                and not tail.value and data, "ambiguous-window-owner")
        return data[0]
    finally:
        if data:
            lib.XFree(data)


def copy_pixels(lib, display, root, x, y):
    require(0 <= x <= 4096 and 0 <= y <= 4096, "out-of-bounds")
    raw = lib.XGetImage(display, root, x, y, WIDTH, HEIGHT, W(-1), 2)
    require(raw, "no-root-frame")
    try:
        frame = raw.contents
        require((frame.width, frame.height, frame.order, frame.offset, frame.format) ==
                (WIDTH, HEIGHT, 0, 0, 2) and (frame.depth, frame.bits, frame.stride) ==
                (24, 32, WIDTH * 4) and frame.data
                and (frame.red, frame.green, frame.blue) == (0xff0000, 0xff00, 0xff),
                "unexpected-root-format")
        data = c.string_at(frame.data, WIDTH * HEIGHT * 4)
        rgb = bytearray(FRAME)
        rgb[0::3], rgb[1::3], rgb[2::3] = data[2::4], data[1::4], data[0::4]
        return bytes(rgb)
    finally:
        lib.XDestroyImage(raw)


def sample(pid: int) -> bytes:
    # Only the offline launcher's private Xauthority and tmpfs are visible.
    require(pid > 1 and os.environ.get("XAUTHORITY") == "/etc/qa-xauth"
            and os.readlink("/proc/1/exe").endswith("/bwrap")
            and not Path("/workspace").exists() and loopback_only(), "wrong-display-context")
    lib = xlib()
    display = lib.XOpenDisplay(None)
    require(display, "display-unavailable")
    try:
        root = lib.XDefaultRootWindow(display)
        xid, x, y = unique_window(lib, display, root)
        require(owner_pid(lib, display, xid) == pid, "foreign-window")
        pixels = copy_pixels(lib, display, root, x, y)
        require(unique_window(lib, display, root) == (xid, x, y)
                and owner_pid(lib, display, xid) == pid, "replaced-window")
        return HEADER.pack(xid, x, y) + pixels
    finally:
        lib.XCloseDisplay(display)


def png(rgb: bytes) -> bytes:
    require(len(rgb) == FRAME, "wrong-frame-size")

    def chunk(name, contents):
        return struct.pack(">I", len(contents)) + name + contents + struct.pack(">I", zlib.crc32(name + contents))

    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    lines = b"".join(b"\0" + rgb[start:start + WIDTH*3] for start in range(0, FRAME, WIDTH*3))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(lines)) + chunk(b"IEND", b""))


def marker(rgb: bytes) -> bool:
    """The compiled green background must also contain light text near the top."""
    require(len(rgb) == FRAME, "wrong-frame-size")
    top = rgb[:WIDTH*3*100]
    return (top.count(WHITE) > 100 and top.count(GREEN) > WIDTH * 70
            and rgb[WIDTH*3*100:] == GREEN * (WIDTH * (HEIGHT-100)))


def capture(phase: str, pid: int, previous: dict | None = None) -> dict:
    require(phase in ("blank", "fixture") and (phase == "blank") == (previous is None),
            "bad-frame-phase")
    result = subprocess.run(
        ["/usr/bin/python3", "-B", "-S", "/probe/x11_surface.py", str(pid)],
        stdin=subprocess.DEVNULL, capture_output=True, timeout=2.5,
    )
    if result.returncode != 0:
        return {"observed": False, "owner": pid, "reason": "unverified-x11-surface"}
    require(len(result.stdout) == HEADER.size + FRAME, "incomplete-x11-capture")
    xid, x, y = HEADER.unpack_from(result.stdout)
    rgb = result.stdout[HEADER.size:]
    image = png(rgb)
    frame = {"owner": pid, "xid": xid, "x": x, "y": y, "marker": marker(rgb),
             "sha256": hashlib.sha256(image).hexdigest(), "bytes": len(image), "observed": True}
    if previous:
        require(all(frame[k] == previous[k] for k in ("owner", "xid", "x", "y")), "stale-window")
        require(previous["sha256"] != frame["sha256"], "unchanged-frame")
    with (STATE / (phase + ".png")).open("xb") as target:
        target.write(image)
    return frame


if __name__ == "__main__":
    sys.stdout.buffer.write(sample(int(sys.argv[1])))
