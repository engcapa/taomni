"""Unprivileged recorder outside both private namespaces, for one QA launch."""
from __future__ import annotations

import array
import hashlib
import os
from pathlib import Path
import socket
import stat
import struct
import subprocess
import threading

from distribution import require
from sandbox_observer import identity
from weston_evidence import assess, check_observation
from weston_pixels import SIZE, differences

PACKET = struct.Struct("=10I")
FIELDS = ("seq", "roots", "main", "object", "width", "height",
          "bufferWidth", "bufferHeight", "outputs")
CREDENTIAL = struct.Struct("=iII")


def frame_digest(fd: int, record: dict | None = None) -> str:
    import fcntl
    # linux/fcntl.h on x86-64. Some Python builds omit these constants.
    length = os.fstat(fd)
    require(stat.S_ISREG(length.st_mode) and length.st_size == SIZE and length.st_nlink == 0
            and fcntl.fcntl(fd, getattr(fcntl, "F_GET_SEALS", 1034)) == 0x0f,
            "unsealed or wrong-size frame")
    data = os.pread(fd, SIZE, 0)
    require(len(data) == SIZE, "short compositor buffer")
    if record is not None:
        record["difference"] = differences(data)
    return hashlib.sha256(data).hexdigest()


def check_process(pidfd: int, launcher: int, image: Path) -> dict:
    # A pidfd obtained from the client connection socket is passed only to
    # this observer. Resolve it in the original /proc mount while it is live.
    require(os.readlink(f"/proc/self/fd/{pidfd}") == "anon_inode:[pidfd]", "expected pidfd")
    info = Path(f"/proc/self/fdinfo/{pidfd}")
    before = info.read_bytes()
    pid, = [int(row.split()[1]) for row in before.splitlines() if row.startswith(b"Pid:")]
    require(pid > 1 and launcher > 1 and pid != launcher, "retired or unrelated process")
    root = Path("/proc") / str(pid)
    started, parent, state = identity(root)
    count = 0
    ancestor = parent
    while ancestor > 1 and ancestor != launcher and count < 12:
        ancestor = identity(Path("/proc") / str(ancestor))[1]
        count += 1
    require(ancestor == launcher and state not in ("Z", "X") and (root / "exe").samefile(image),
            "not the active launched image")
    nested, = [line.split()[1:] for line in (root / "status").read_text().splitlines()
               if line.startswith("NSpid:")]
    require(len(nested) > 1 and int(nested[0]) == pid and int(nested[-1]) > 1,
            "missing private process identity")
    require(info.read_bytes() == before and (root / "exe").samefile(image)
            and identity(root)[:2] == (started, parent), "changed frame owner")
    return {"pid": pid, "local": int(nested[-1]), "start": started}


def receive(connection: socket.socket, sender: int, launcher: int, image: Path) -> dict:
    room = socket.CMSG_SPACE(8) + socket.CMSG_SPACE(CREDENTIAL.size)
    body, ancillary, flags, _ = connection.recvmsg(PACKET.size, room, socket.MSG_CMSG_CLOEXEC)
    rights = array.array("i")
    try:
        for layer, key, data in ancillary:
            if (layer, key) == (socket.SOL_SOCKET, socket.SCM_RIGHTS):
                rights.frombytes(data[:len(data) - len(data) % rights.itemsize])
        require(len(body) == PACKET.size and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC)
                and len(ancillary) == 2 and len(rights) in (1, 2), "unexpected buffer packet")
        credentials = [data for layer, key, data in ancillary
                       if (layer, key) == (socket.SOL_SOCKET, socket.SCM_CREDENTIALS)]
        require(credentials == [CREDENTIAL.pack(sender, os.getuid(), os.getgid())], "foreign compositor")
        version, *values = PACKET.unpack(body)
        require(version == 1, "bad observation version")
        row = dict(zip(FIELDS, values, strict=True))
        row.update(check_process(rights[0], launcher, image))
        row["difference"] = None
        row["sha256"] = frame_digest(rights[1], row) if len(rights) == 2 else None
        return row
    finally:
        for fd in rights:
            os.close(fd)


class Monitor:
    """One local sensor per disposable compositor. No path or FD enters CEF."""

    def __init__(self, work: Path, module: Path, image: Path, tool: dict):
        self.work = work
        self.module = module
        self.image = image
        self.record = {"version": 2, "tool": tool, "error": None, "frames": []}
        self.endpoint = work / "pixels.sock"
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        self.connection = None
        try:
            self.listener.bind(str(self.endpoint))
            self.listener.listen(1)
            self.listener.settimeout(3)
        except BaseException:
            self.listener.close()
            raise

    def mounts(self) -> list[str]:
        return ["--ro-bind", str(self.module), "/opt/watch.so",
                "--ro-bind", str(self.endpoint), "/run/observer"]

    def attach(self, peer: dict):
        self.connection, _ = self.listener.accept()
        cred = self.connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, CREDENTIAL.size)
        require(cred == CREDENTIAL.pack(peer["pid"], os.getuid(), os.getgid()), "wrong compositor peer")
        self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        self.connection.settimeout(.1)
        self.record.update(compositorPid=peer["pid"], compositorStart=peer["start"])

    def collect(self, launcher: int, done: threading.Event):
        frames = self.record["frames"]
        while not done.is_set():
            if len(frames) == 256:
                self.record["error"] = "overflow"
                return
            try:
                frames.append(receive(self.connection, self.record["compositorPid"], launcher, self.image))
            except TimeoutError:
                continue
            except (ValueError, OSError) as exc:
                print("Rejected buffer", type(exc).__name__, str(exc)[:100], flush=True)
                self.record["error"] = "rejected"
                return
            except Exception:
                self.record["error"] = "lost"
                return

    def run(self, command: list[str], environment: dict, timeout=100, *, client=False):
        require(self.connection is not None, "no compositor")
        with subprocess.Popen(command, env=environment, stdin=subprocess.PIPE if client else subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            done = threading.Event()
            worker = threading.Thread(target=self.collect, args=(child.pid, done))

            def finish_recording():
                done.set()
                worker.join(timeout=3)
                require(not worker.is_alive(), "unresponsive compositor observer")

            worker.start()
            try:
                if client:
                    for _ in range(120):
                        if (len(self.record["frames"]) >= 4 or self.record["error"]
                                or child.poll() is not None):
                            break
                        done.wait(.05)
                    # Keep the synthetic owner alive while the last PID and
                    # buffer are checked. Never drive CEF through this pipe.
                    finish_recording()
                out, err = child.communicate(input=b"\n" if client else None, timeout=timeout)
            except BaseException:
                if child.poll() is None:
                    child.kill()
                    child.wait()
                raise
            finally:
                if worker.is_alive():
                    finish_recording()
            return subprocess.CompletedProcess(command, child.returncode, out, err)

    def finish(self, report: dict):
        report["weston"] = self.record
        self.record["consistentBlank"] = assess(report)
        check_observation(report)

    def close(self):
        if self.connection is not None:
            self.connection.close()
        self.listener.close()
