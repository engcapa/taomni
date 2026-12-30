"""Physical X11 input on a disposable, isolated English WebKitGTK desktop."""

import json
import os
from pathlib import Path
import subprocess
import time

import gi
from PIL import ImageGrab


gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


OUT = Path("/output")
FRAME = "Taomni"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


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


class Window:
    def __init__(self, pid):
        self.pid = pid
        self.exe = Path(f"/proc/{pid}/exe")
        require(self.exe.samefile("/opt/qa/taomni"), "Foreign application process")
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
            raise RuntimeError("Application window missing")
        require("libwebkit2gtk" in self.exe.with_name("maps").read_text(), "WebKitGTK required")
        Atspi.init()
        subprocess.run(["wmctrl", "-ia", self.main], check=True, timeout=4)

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
        raise RuntimeError("Expected the active " + title)

    def wait_for(self, stem, role, name):
        rows = self.observe(stem, lambda state: any(
            (kind, text) == (role, name) for kind, text, _ in state
        ))
        locate(rows, role, name)
        return rows

    def observe(self, stem, ready, attempts=30, sample=walk):
        for _ in range(attempts):
            self.active()
            try:
                root = Atspi.get_desktop(0)
                rows = []
                for i in range(root.get_child_count()):
                    node = root.get_child_at_index(i)
                    if node and node.get_process_id() == self.pid:
                        sample(node, rows)
            except GLib.Error as error:
                # A partially mapped WebKit page may not answer the first
                # query. Never act on a partial snapshot or repeat an input.
                transient = ("Did not receive a reply", "timeout from dbind",
                             "No such interface “org.a11y.atspi.Accessible” on object at path")
                if not any(reason in str(error) for reason in transient):
                    raise
                print("Discarded incomplete AT-SPI snapshot", stem, flush=True)
                time.sleep(.2)
                continue
            if ready(rows):
                self.active()
                screenshot(stem)
                (OUT / (stem + ".json")).write_text(json.dumps(rows))
                return rows
            time.sleep(.3)
        screenshot(stem + "-missing")
        raise RuntimeError("Missing expected controls for " + stem)

    def input(self, *args, title=FRAME, settle=.5):
        self.active(title)
        subprocess.run(["xdotool", *args], check=True, timeout=8)
        time.sleep(settle)

    def control(self, rows, role, name, *, hover=False):
        x, y, w, h = locate(rows, role, name)
        action = [] if hover else ["click", "1"]
        self.input("mousemove", str(x + w // 2), str(y + h // 2), *action)
