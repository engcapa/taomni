"""One QA WebView, a fixed data protocol, and one outstanding frame.

An independent QA owner supplies a fresh capability over its private stdin.
No HTTP page, filesystem endpoint, discovery service or persistent listener.
"""
from __future__ import annotations

from contextlib import contextmanager
import hmac
from pathlib import Path
import queue
import re
import stat
import struct
import threading
import time

from PIL import Image

WIRE = struct.Struct("<BBHHHI")
FRAME = struct.Struct("<III")
EXTENT = (800, 500)
SIZE = 4 * EXTENT[0] * EXTENT[1]
ORIGINS = {"win32": "http://tauri.localhost", "linux": "tauri://localhost",
           "darwin": "tauri://localhost"}


def require(ok):
    if not ok:
        raise ValueError("invalid QA workbench exchange")


def command(data):
    require(type(data) is bytes and len(data) == WIRE.size)
    code, tab, x, y, detail, epoch = WIRE.unpack(data)
    action = chr(code)
    require(tab and epoch)
    if action in "CML":
        require(x < 800 and y < 500 and (detail in (1, 2) if action == "L" else not detail))
    else:
        require(not x and not y)
        if action == "G":
            require(detail in (1, 2))
        elif action == "K":
            require(detail in (8, 13, 35, 36, 37, 38, 39, 40, 46))
        elif action == "T":
            require(32 <= detail != 127 and not 0xd800 <= detail <= 0xdfff)
        elif action == "P":
            require(detail)
        else:
            require(action in "NJAXBFRSHVDU" and not detail)
    return action, tab, epoch, detail


def read_frame(root: Path) -> bytes:
    path = root / "view.bgra"
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and path.resolve(strict=True) == path
            and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            and info.st_size == SIZE)
    with path.open("rb") as stream:
        pixels = stream.read(SIZE + 1)
    path.unlink()
    require(len(pixels) == SIZE)
    return Image.frombytes("RGBA", EXTENT, pixels, "raw", "BGRA").tobytes()


class Exchange:
    def __init__(self, channel):
        self.channel = channel
        self.pending = None
        self.active = self.highest = 0
        self.tabs = set()
        self.unconfirmed = set()
        self.epoch = 1
        self.hidden = False
        self.closed = False
        self.metrics = {"frames": 0, "bytes": 0, "commands": 0, "tabsOpened": 0,
                        "peakTabs": 0, "acks": 0, "ackMs": [], "privateTabs": 0}

    def poll(self, forward):
        try:
            data = self.channel.recv(timeout=0)
        except TimeoutError:
            return
        if data == "close":
            require(self.metrics["acks"] > 0 and not self.closed and not self.unconfirmed)
            self.closed = True
            return
        action, tab, epoch, detail = command(data)
        if action == "P":
            require(self.pending == (tab, epoch, detail))
            self.pending = None
            self.metrics["acks"] += 1
            if len(self.metrics["ackMs"]) < 512:
                self.metrics["ackMs"].append(round((time.monotonic() - self.posted) * 1000, 2))
        else:
            require(epoch == self.epoch)
            if action in "NJ":
                require(tab > self.highest and len(self.tabs) < 8)
                if action == "J":
                    self.unconfirmed.add(tab)
                self.tabs.add(tab)
                self.highest = tab
                self.metrics["tabsOpened"] += 1
                self.metrics["peakTabs"] = max(len(self.tabs), self.metrics["peakTabs"])
            require(tab in self.tabs)
            if action in "ANJ":
                self.active = tab
                self.epoch += 1
            elif action == "X":
                self.tabs.remove(tab)
                if tab == self.active:
                    self.active = 0
                    self.epoch += 1
            else:
                require(tab == self.active and (not self.hidden or action == "V"))
                self.hidden = action == "H"
            self.metrics["commands"] += 1
        forward(data)

    def event(self, line: str, root: Path):
        if match := re.fullmatch(r"isolated ([1-9][0-9]{0,2})", line):
            tab = int(match[1])
            require(tab in self.unconfirmed)
            self.unconfirmed.remove(tab)
            self.metrics["privateTabs"] += 1
            self.channel.send(line)
            return
        result = re.fullmatch(r"(?:state ([1-9]\d{0,2}) ([1-9]\d{0,8}) ([012]) ([0-7])"
                              r"|view ([1-9]\d{0,2}) ([1-9]\d{0,8}) ([1-9]\d{0,4}))", line, re.ASCII)
        require(result)
        if result[1]:
            require(int(result[1]) not in self.unconfirmed)
            require(0 < int(result[1]) <= self.highest and int(result[2]) <= self.epoch)
            if not self.closed:
                self.channel.send(line)
            return
        tab, epoch, seq = map(int, result.groups()[4:])
        require(tab not in self.unconfirmed)
        require(tab <= self.highest and epoch <= self.epoch and seq <= 65535 and self.pending is None)
        self.pending = (tab, epoch, seq)
        pixels = read_frame(root)
        if self.closed:
            return
        self.posted = time.monotonic()
        self.channel.send(FRAME.pack(*self.pending) + pixels)
        self.metrics["frames"] += 1
        self.metrics["bytes"] += len(pixels)


@contextmanager
def paired(platform, token):
    # Imported only for an explicitly selected, independently authorized run.
    from websockets.sync.server import serve
    require(platform in ORIGINS and re.fullmatch("[0-9a-f]{64}", token))
    claimed = queue.Queue(maxsize=1)
    finished = threading.Event()
    lock = threading.Lock()

    def accept(ws):
        if ws.request.path != "/" or not lock.acquire(blocking=False):
            return
        try:
            value = ws.recv(timeout=3)
            require(isinstance(value, str) and value.isascii() and hmac.compare_digest(value, token))
        except Exception:
            lock.release()
            return
        claimed.put(ws)
        finished.wait(240)

    with serve(accept, "127.0.0.1", 0, origins=[ORIGINS[platform]], compression=None,
               max_size=128, max_queue=16, open_timeout=3, close_timeout=1) as listener:
        thread = threading.Thread(target=listener.serve_forever, daemon=True)
        thread.start()
        try:
            print("WORKBENCH-PORT", listener.socket.getsockname()[1], flush=True)
            channel = claimed.get(timeout=45)
            listener.shutdown()
            yield Exchange(channel)
        finally:
            finished.set()
            listener.shutdown()
            thread.join(timeout=3)
