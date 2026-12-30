"""Use the same physical dialog and row controls for both bookmark formats."""

from pathlib import Path
import time

from portable import URL, require
from window_controls import FRAME, OUT, Window, locate, screenshot

TREE = "Search sessions"
PICKER = "Select File"


class Desktop(Window):
    def __init__(self, pid):
        super().__init__(pid)
        self.pickers = []
        home = self.wait_for("home", "toggle button", "Sessions")
        self.control(home, "toggle button", "Sessions")
        self.rows = self.wait_for("sessions", "entry", TREE)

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
