"""Physical X11 input on a disposable, isolated English WebKitGTK desktop."""

import json
import os
from pathlib import Path
import subprocess
import time

import gi
from PIL import ImageGrab

from portable import URL, require

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


OUT = Path("/output")
TREE = "Search sessions"
FRAME = "Taomni"
PICKER = "Select File"


def read(*args):
    return subprocess.check_output(args, text=True, timeout=4).strip()


def walk(root, rows, depth=0):
    require(depth < 60 and len(rows) < 1024, "Unexpected accessibility tree")
    name = root.get_name()
    role = root.get_role_name()
    if root.get_state_set().contains(Atspi.StateType.SHOWING) and root.get_component_iface():
        rect = root.get_extents(Atspi.CoordType.SCREEN)
        if rect.width > 0 and rect.height > 0:
            rows.append((role, name[:720], (rect.x, rect.y, rect.width, rect.height)))
    for index in range(root.get_child_count()):
        child = root.get_child_at_index(index)
        if child:
            walk(child, rows, depth + 1)


def locate(rows, role, name):
    box, = [r for kind, text, r in rows if (kind, text) == (role, name)]
    x, y, w, h = box
    require(x >= 0 and y >= 0 and x + w <= 1440 and y + h <= 900, "Control outside test screen")
    return box


def screenshot(stem):
    ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).save(OUT / (stem + ".png"))


class Desktop:
    def __init__(self, pid):
        self.pid = pid
        self.pickers = []
        self.exe = Path(f"/proc/{pid}/exe")
        require(self.exe.samefile("/opt/qa/taomni"), "Foreign QA process")
        for _ in range(250):
            # _NET_CLIENT_LIST is absent until the first window is mapped.
            result = subprocess.run(["wmctrl", "-lpG"], text=True, capture_output=True, timeout=4)
            windows = result.stdout.splitlines() if result.returncode == 0 else []
            matches = [line.split()[0] for line in windows
                       if line.split()[2] == str(pid) and line.endswith(" " + FRAME)
                       and int(line.split()[5]) > 650]
            if matches:
                self.main, = matches
                break
            time.sleep(.2)
        else:
            raise RuntimeError("QA window missing")
        require("libwebkit2gtk" in self.exe.with_name("maps").read_text(), "WebKitGTK required")
        Atspi.init()
        subprocess.run(["wmctrl", "-ia", self.main], check=True, timeout=4)
        home = self.wait_for("home", "toggle button", "Sessions")
        self.control(home, "toggle button", "Sessions")
        self.rows = self.wait_for("sessions", "entry", TREE)

    def active(self, title=FRAME):
        for _ in range(80):
            try:
                window = read("xdotool", "getactivewindow")
                owner = read("xdotool", "getwindowpid", window)
                label = read("xdotool", "getwindowname", window)
            except subprocess.CalledProcessError:
                time.sleep(.1)
                continue
            require(owner == str(self.pid) and self.exe.samefile("/opt/qa/taomni"),
                    "Input owner changed")
            if label == title and (int(window) == int(self.main, 16)) == (title == FRAME):
                return window
            time.sleep(.1)
        raise RuntimeError("Expected the active QA " + title)

    def wait_for(self, stem, role, name):
        for _ in range(30):
            self.active()
            try:
                root = Atspi.get_desktop(0)
                rows = []
                for i in range(root.get_child_count()):
                    node = root.get_child_at_index(i)
                    if node and node.get_process_id() == self.pid:
                        walk(node, rows)
            except GLib.Error as error:
                # A partially mapped WebKit page may not answer the first
                # query. Never act on a partial snapshot or repeat an input.
                if "Did not receive a reply" not in str(error):
                    raise
                print("Discarded timed-out AT-SPI snapshot", stem, flush=True)
                continue
            if any((kind, text) == (role, name) for kind, text, box in rows):
                self.active()
                screenshot(stem)
                (OUT / (stem + ".json")).write_text(json.dumps(rows))
                locate(rows, role, name)
                return rows
            time.sleep(.3)
        screenshot(stem + "-missing")
        raise RuntimeError("Expected a visible " + name)

    def input(self, *args, title=FRAME, settle=.5):
        self.active(title)
        subprocess.run(["xdotool", *args], check=True, timeout=8)
        time.sleep(settle)

    def control(self, rows, role, name, *, hover=False):
        x, y, w, h = locate(rows, role, name)
        action = [] if hover else ["click", "1"]
        self.input("mousemove", str(x + w // 2), str(y + h // 2), *action)

    def picker(self, stem, filename):
        x, _, w, _ = locate(self.rows, "entry", TREE)
        _, top, _, h = locate(self.rows, "frame", FRAME)
        self.input("mousemove", str(x + w // 2), str(top + h // 2), "click", "3")
        item = "Import Taomni sessions"
        menu = self.wait_for(stem + "-menu", "menu item", item)
        if filename and filename.endswith(".csv"):
            self.control(menu, "menu item", "Import sessions from third-party programs", hover=True)
            item = "Import sessions from a CSV file"
            menu = self.wait_for(stem + "-submenu", "menu item", item)
        self.control(menu, "menu item", item)
        window = self.active(PICKER)
        screenshot(stem + "-picker")
        started = time.monotonic()
        if filename:
            # A quick selection alone misses detached inputs that disappear
            # while WebKit is waiting for the native file dialog.
            time.sleep(8)
        require(self.active(PICKER) == window, "Picker owner changed during selection")
        self.pickers.append({"file": filename, "pid": self.pid, "window": window,
                             "title": PICKER, "dwellMs": round((time.monotonic() - started) * 1000)})
        return window

    def cancel_picker(self):
        self.picker("dismiss", None)
        self.input("key", "--clearmodifiers", "Escape", title=PICKER)
        self.rows = self.wait_for("dismiss-after", "entry", TREE)

    def preview(self, stem, filename, expected_name):
        window = self.picker(stem, filename)
        self.input("key", "--clearmodifiers", "alt+Home", title=PICKER)
        self.input("key", "--clearmodifiers", "ctrl+l", title=PICKER, settle=0)
        path = Path("/opt/case/inputs") / filename
        self.input("type", "--clearmodifiers", "--delay", "20", "--", str(path), title=PICKER)
        require(self.active(PICKER) == window, "File chooser changed")
        screenshot(stem + "-path")
        self.input("key", "--clearmodifiers", "alt+o", title=PICKER)
        rows = self.wait_for(stem + "-preview", "button", "Import")
        locate(rows, "table cell", expected_name)
        locate(rows, "check box", "Toggle " + expected_name)
        locate(rows, "table cell", URL)
        return rows

    def decide(self, rows, stem, button):
        self.control(rows, "button", button)
        self.rows = self.wait_for(stem, "entry", TREE)

    def open_row(self, index, stem):
        # The non-selectable user tree has no AT-SPI children on this WebKit.
        # Restrict physical double clicks to the first two 24px rows on the
        # exact default layout. Verify the affected record in SQLite separately.
        a, b, width, height = locate(self.rows, "frame", FRAME)
        x, y, w, h = locate(self.rows, "entry", TREE)
        require(index in (0, 1) and (width, height) == (1280, 800)
                and x - a == 236 and y - b == 4 and h == 22, "Unexpected session layout")
        self.input("mousemove", str(a + 140), str(b + 62 + 24 * index),
                   "click", "--repeat", "2", "--delay", "95", "1")
        rows = self.wait_for(stem, "button", "Open in system browser")
        locate(rows, "button", "Cancel")
        locate(rows, "button", "Copy link")
        return rows
