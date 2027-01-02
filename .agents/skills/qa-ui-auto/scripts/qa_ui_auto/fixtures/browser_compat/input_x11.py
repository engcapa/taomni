"""Physical XTest input on an isolated X server. Bind clients using X-Resource."""
from __future__ import annotations

from functools import partial
from pathlib import Path
import os
import re
import subprocess
import time

from ...browser_x11_client_geometry import read
from ...linux_ime import current_fcitx_engine
from ...steps import StepError
from .monitor import until
from .package import check


def run(*args):
    return subprocess.run(list(map(str, args)), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          check=True, timeout=5, text=True).stdout.strip()


def fcitx_engine():
    # Jammy supports engine selection with fcitx5-remote -s, but only the
    # session controller can report the active input method on that release.
    try:
        return current_fcitx_engine()
    except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
        raise StepError("Could not observe the private fcitx5 input method over D-Bus") from exc


class Backend:
    def __init__(self, *, outer=False):
        import psutil
        from Xlib import display
        screen = os.environ.get("TAOMNI_QA_BROWSER_INPUT_DISPLAY" if outer else "DISPLAY")
        self.screen = screen
        server = psutil.Process(int(os.environ.get("TAOMNI_QA_BROWSER_XSERVER", "0")))
        check(screen and re.fullmatch(":[1-9][0-9]{1,4}", screen) and server.uids().real == os.getuid()
              and server.name() in ("Xvfb", "Xwayland") and screen in server.cmdline()
              and os.getenv("TAOMNI_QA_BROWSER_LAB") == str(Path("/proc/self/ns/net").stat().st_ino),
              "Physical input requires the dedicated comparison X server")
        expected = "Xwayland" if os.getenv("TAOMNI_QA_BROWSER_DISPLAY") == "xwayland" else "Xvfb"
        check(server.name() == expected and (outer or os.getenv("GDK_BACKEND") == "x11"),
              "The actual X server differs from the selected backend")
        self.x = display.Display(screen)
        self.root = self.x.screen().root
        check(self.x.has_extension("X-Resource") and self.x.has_extension("XTEST"),
              "No X-Resource owner or XTest support")

    def close(self):
        self.x.close()

    def pids(self, handle):
        from Xlib.ext import res
        reply = self.x.res_query_client_ids([{"client": int(handle), "mask": res.LocalClientPIDMask}])
        return {int(pid) for row in reply.ids for pid in row.value}

    def windows(self):
        from Xlib import X, error
        atoms = self.x.intern_atom
        prop = self.root.get_full_property(atoms("_NET_CLIENT_LIST_STACKING"), X.AnyPropertyType)
        result = []
        if prop is None:
            return result
        for wid in prop.value:
            try:
                win = self.x.create_resource_object("window", int(wid))
                if win.get_attributes().map_state != X.IsViewable:
                    continue
                title = win.get_full_property(atoms("_NET_WM_NAME"), X.AnyPropertyType)
                if title is None:
                    continue
                owners = self.pids(wid)
                if len(owners) == 1:
                    result.append((int(wid), owners.pop(), bytes(title.value).decode("utf-8", "replace")))
            except (error.XError, OSError):
                continue
        return result

    def foreground(self):
        return int(run("xdotool", "getactivewindow"))

    def activate(self, window):
        run("xdotool", "windowactivate", "--sync", window.handle)

    def rect(self, window):
        box = read(str(window.handle))
        return tuple(box[k] for k in ("x", "y", "width", "height"))

    def deliver(self, *args):
        return run(*args)

    def key(self, combo):
        names = {"Control": "ctrl", "Shift": "shift", "Meta": "super", "Alt": "alt", "Enter": "Return",
                 "=": "equal", "0": "0", " ": "space", "[": "bracketleft", "]": "bracketright"}
        chord = "+".join(names.get(k, k) for k in combo)
        self.deliver("xdotool", "key", "--delay", 48, chord)

    def click(self, window, x, y, button):
        run("xdotool", "mousemove", x, y)
        check(self.foreground() == window.handle and self.pids(window.handle) == {window.pid},
              "X11 foreground changed before pointer delivery")
        point = run("xdotool", "getmouselocation", "--shell").splitlines()
        check(point[:2] == [f"X={x}", f"Y={y}"], "X11 pointer moved")
        if button is None:
            return
        run("xdotool", "click", button)

    def ime(self, window, send, *, await_commit=None):
        if os.getenv("TAOMNI_QA_BROWSER_IME") == "ibus":
            expected = "unix:path=" + str(Path(os.environ["XDG_RUNTIME_DIR"]) / "test-ibus")
            check(os.getenv("IBUS_ADDRESS") == expected, "Unexpected input bus")
            read_engine = partial(run, "ibus", "engine")
            select_engine = ("gdbus", "call", "--address", expected, "--dest", "org.freedesktop.IBus",
                             "--object-path", "/org/freedesktop/IBus", "--method",
                             "org.freedesktop.IBus.SetGlobalEngine")
            english, chinese = "xkb:us::eng", "libpinyin"
        else:
            read_engine = fcitx_engine
            select_engine = ("fcitx5-remote", "-s")
            english, chinese = "keyboard-us", "pinyin"
        before = read_engine()
        check(before in (english, chinese), "Missing the private test input profile")
        try:
            run(*select_engine, english)
            until(lambda: read_engine() == english, "English input did not activate", 2)
            send("x")
            run(*select_engine, chinese)
            until(lambda: read_engine() == chinese, "Pinyin input did not activate", 2)
            for key in "nihao ":
                send(key)
                time.sleep(.09)
            # WebKitGTK may still be processing Space when XTest returns.
            # Restoring the layout mid-preedit can split one composition.
            if await_commit is not None:
                await_commit()
        finally:
            run(*select_engine, before)
            until(lambda: read_engine() == before, "Original input method did not return", 2)

    def clipboard(self):
        result = subprocess.run(["xclip", "-selection", "clipboard", "-out", "-target", "UTF8_STRING"],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=2)
        return result.stdout.decode("utf-8") if not result.returncode else ""

    def clear(self):
        # Empty ownership expires with the isolated display.
        subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=b"",
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=3, check=True)

    def capture(self, box):
        from PIL import ImageGrab
        return ImageGrab.grab(bbox=box, xdisplay=os.environ["DISPLAY"])
