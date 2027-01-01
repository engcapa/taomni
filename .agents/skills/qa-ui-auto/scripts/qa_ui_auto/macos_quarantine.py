"""Read the original Darwin quarantine marker on a caller-owned open file.

Python's os.getxattr is Linux-only. Use the documented Darwin fgetxattr(2)
ABI; this module has no write/remove operation and never serializes the value.
"""
from __future__ import annotations

import ctypes
import stat
import os

_ATTRIBUTE = b"com.apple.quarantine"
_MAX_BYTES = 4096


def _reader():
    # libSystem is already in the process. Do not search PATH, load a helper
    # from the working directory or execute a command with a fixture filename.
    fn = ctypes.CDLL(None, use_errno=True).fgetxattr
    fn.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_size_t,
                   ctypes.c_uint32, ctypes.c_int]
    fn.restype = ctypes.c_ssize_t
    return fn


def has_quarantine(fd: int) -> bool:
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        return False
    try:
        read = _reader()
    except (AttributeError, OSError):
        # No getter cannot be evidence that the quarantine marker exists.
        return False
    size = read(fd, _ATTRIBUTE, None, 0, 0, 0)
    if not len(b"0081;") <= size <= _MAX_BYTES:
        return False
    value = ctypes.create_string_buffer(size)
    if read(fd, _ATTRIBUTE, value, size, 0, 0) != size:
        return False
    return value.raw.startswith(b"0081;")
