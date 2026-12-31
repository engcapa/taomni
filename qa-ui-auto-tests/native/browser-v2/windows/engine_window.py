"""Verify the browser image, window ownership and fixture pixels independently."""
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path

from PIL import ImageGrab
import psutil

from candidate import CLIENT, require
from engine_protocol import fixture_pixels
from win_process import api, checked

user = c.WinDLL("user32", use_last_error=True)
window_pid = api(user, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
visible = api(user, "IsWindowVisible", w.BOOL, w.HWND)
dpi = api(user, "GetDpiForWindow", w.UINT, w.HWND)
top_level = api(user, "GetAncestor", w.HWND, w.HWND, w.UINT)


def loaded_libraries(pid: int, runtime: Path) -> list[str]:
    expected = {CLIENT, "chrome_elf.dll", "libcef.dll"}
    found = set()
    for entry in psutil.Process(pid).memory_maps(grouped=True):
        path = Path(entry.path)
        if path.name.lower() in expected:
            require(path.resolve() == runtime / path.name, "unexpected CEF library location")
            found.add(path.name.lower())
    require(found == expected, "missing mapped CEF libraries " + repr(expected - found))
    return sorted(found)


def window_receipt(hwnd: int, pid: int) -> dict:
    owner = w.DWORD()
    checked(window_pid(hwnd, c.byref(owner)))
    require(owner.value == pid and bool(visible(hwnd)), "missing visible window or owner mismatch")
    require(top_level(hwnd, 2) == hwnd and dpi(hwnd) > 0, "control window is not a top level HWND")
    return {"ownerPid": pid, "hwnd": hwnd, "dpi": dpi(hwnd), "topLevel": True}


def frame(hwnd: int, path: Path) -> bool:
    # Capture this HWND only. No desktop-wide screenshot or user content.
    image = ImageGrab.grab(window=hwnd)
    image.save(path)
    return fixture_pixels(image)
