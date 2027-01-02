"""Send seat events only to native xdg-shell windows in a nested QA desktop."""
from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import struct
import subprocess

from ...browser_x11_client_geometry import parse
from .input_x11 import Backend as XSeat, run
from .package import check


def views(tree):
    if tree.get("shell") == "xdg_shell" and tree.get("visible") and type(tree.get("pid")) is int:
        yield tree
    for child in tree.get("nodes", []) + tree.get("floating_nodes", []):
        yield from views(child)


def client_rect(node):
    box, client = node["rect"], node["window_rect"]
    bounds = (box["x"] + client["x"], box["y"] + client["y"], client["width"], client["height"])
    check(all(type(n) is int for n in bounds) and min(bounds[:2]) >= 0 and min(bounds[2:]) > 0
          and bounds[0] + bounds[2] <= 1800 and bounds[1] + bounds[3] <= 960,
          "Wayland client is not inside the measured output")
    return bounds


class Backend(XSeat):
    def __init__(self):
        import psutil
        check("DISPLAY" not in os.environ and os.getenv("TAOMNI_QA_BROWSER_DISPLAY") == "wayland"
              and os.getenv("GDK_BACKEND") == "wayland", "Refusing a mixed Wayland session")
        super().__init__(outer=True)
        self.seat = psutil.Process(int(os.environ["TAOMNI_QA_BROWSER_COMPOSITOR"]))
        runtime = Path(os.environ["XDG_RUNTIME_DIR"])
        self.ipc = runtime / f"sway-ipc.{os.getuid()}.{self.seat.pid}.sock"
        check(self.ipc.is_socket() and str(self.ipc) == os.environ["SWAYSOCK"]
              and self.seat.name() == "sway" and self.seat.uids().real == os.getuid()
              and Path(f"/proc/{self.seat.pid}/ns/net").stat().st_ino == Path("/proc/self/ns/net").stat().st_ino,
              "Unowned Wayland compositor")
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(2)
            client.connect(str(self.ipc))
            pid, uid, _ = struct.unpack("3i", client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
            check((pid, uid) == (self.seat.pid, os.getuid()), "Mismatched compositor process")
        visible = [window for window, pid, _ in XSeat.windows(self) if pid == self.seat.pid]
        check(len(visible) == 1, "Ambiguous compositor seat")
        self.outer, = visible
        self.deliver("xdotool", "windowactivate", "--sync", self.outer)
        self.position()

    def deliver(self, *args):
        return subprocess.run(list(map(str, args)), env=dict(os.environ, DISPLAY=self.screen),
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True,
                              timeout=5, text=True).stdout.strip()

    def position(self):
        check(self.seat.is_running() and self.pids(self.outer) == {self.seat.pid}
              and int(self.deliver("xdotool", "getactivewindow")) == self.outer,
              "Nested seat changed or lost focus")
        result = self.deliver("xwininfo", "-id", hex(self.outer), "-stats")
        box = parse(str(self.outer), result.encode())
        check((box["width"], box["height"]) == (1800, 960), "Nested desktop resized")
        return box["x"], box["y"]

    def tree(self):
        self.position()
        return list(views(json.loads(run("swaymsg", "-r", "-t", "get_tree"))))

    def windows(self):
        return [(node["id"], node["pid"], node["name"]) for node in self.tree() if node.get("name")]

    def foreground(self):
        focused = [node["id"] for node in self.tree() if node.get("focused")]
        return focused[0] if len(focused) == 1 else 0

    def activate(self, window):
        self.rect(window)
        result = json.loads(run("swaymsg", "-r", f"[con_id={int(window.handle)}] focus"))
        check(len(result) == 1 and result[0]["success"], "Wayland focus request failed")

    def rect(self, window):
        selected = [node for node in self.tree() if node["id"] == window.handle
                    and node["pid"] == window.pid and node["name"] == window.title]
        check(len(selected) == 1, "Wayland surface was replaced")
        return client_rect(selected[0])

    def click(self, window, x, y, button):
        before = self.position()
        point = (x + before[0], y + before[1])
        self.deliver("xdotool", "mousemove", *point)
        left, top, width, height = self.rect(window)
        check(before == self.position() and self.foreground() == window.handle
              and left <= x < left + width and top <= y < top + height,
              "Wayland focus or geometry changed before delivery")
        mouse = self.deliver("xdotool", "getmouselocation", "--shell").splitlines()
        check(mouse[:2] == [f"X={point[0]}", f"Y={point[1]}"], "Seat pointer moved")
        if button is None:
            return
        self.deliver("xdotool", "click", button)

    def capture(self, box):
        from PIL import ImageGrab
        x, y = self.position()
        return ImageGrab.grab(bbox=(box[0]+x, box[1]+y, box[2]+x, box[3]+y), xdisplay=self.screen)

    def clipboard(self):
        result = subprocess.run(["wl-paste", "-n", "--type", "text"], stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, timeout=3)
        return result.stdout.decode("utf-8") if not result.returncode else ""

    def clear(self):
        run("wl-copy", "--clear")
