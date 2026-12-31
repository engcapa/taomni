"""A compositor observation can add diagnostics. It may never grant page access."""
from __future__ import annotations

from contextlib import ExitStack
import copy
import hashlib
import os
from pathlib import Path
import socket
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch

from weston_evidence import assess, check_observation, settled_from
from weston_monitor import Monitor, frame_digest, receive, check_process, seat_ready


def white_digest():
    return hashlib.sha256(b"\xff" * (800 * 500 * 4)).hexdigest()


def blank():
    return {
        "seatProof": {"state": "unverified"},
        "backend": "wayland",
        "fixtureReleased": False,
        "events": ["accepted", "initialized", "blank", "close-sent", "stopped", "exited"],
        "display": {"backend": "wayland", "peers": {"weston": {"pid": 582, "start": 33}}},
        "samples": [
            {"blockers": ["wayland-surface-unverified"], "roles": [
                {"pid": 5, "start": 44, "role": "browser", "imageKnown": True,
                 "mappedExpectedCef": True}
            ]} for _ in range(3)
        ],
        "weston": {
            "version": 4, "readySeq": 3, "compositorPid": 582, "compositorStart": 33,
            "tool": {"module": "1" * 64, "client": "2" * 64, "header": "3" * 64},
            "error": None,
            "frames": [
                {"seq": n, "monotonicNs": n * 100000000, "roots": 1, "main": 1, "object": 6,
                 "width": 800, "height": 500, "bufferWidth": 800, "bufferHeight": 500, "outputs": 1,
                 "output": {"status": 2, "x": 0, "y": 0, "window": 0, "sha256": None, "difference": None},
                 "pid": 601, "local": 5, "start": 44, "sha256": white_digest(),
                 "difference": {"changed": 0, "fourth": 0, "inner": 0, "bounds": None}}
                for n in (4, 5, 6)
            ],
            "consistentBlank": True, "outputBlank": False,
        },
    }


class Record(unittest.TestCase):
    def test_observation_is_diagnostic_only(self):
        record = blank()
        expected = copy.deepcopy(record)
        self.assertTrue(assess(record))
        self.assertIsNone(check_observation(record))
        self.assertEqual(record, expected)
        for key in ("backend", "fixtureReleased"):
            invalid = copy.deepcopy(record)
            invalid[key] = True if key == "fixtureReleased" else "xwayland"
            with self.assertRaises(ValueError):
                check_observation(invalid)
        record["samples"][1]["blockers"].clear()
        with self.assertRaises(ValueError):
            check_observation(record)

    def test_any_inconsistent_observation_fails_the_claim(self):
        for key, value in (
            ("pid", 600), ("local", 6), ("start", 42), ("object", 7), ("seq", 9),
            ("width", 801), ("height", 501), ("bufferWidth", 400),
            ("bufferHeight", 250), ("main", 0), ("roots", 2), ("outputs", 0),
            ("sha256", "b" * 64), ("sha256", None),
        ):
            record = blank()
            item = record["weston"]["frames"][1]
            item[key] = value
            if key == "sha256":
                item["difference"] = None if value is None else {
                    "changed": 1, "fourth": 0, "inner": 0, "bounds": [0, 0, 1, 1],
                }
            with self.subTest(key=key, value=value):
                self.assertFalse(assess(record))
                with self.assertRaises(ValueError):
                    check_observation(record)
                record["weston"]["consistentBlank"] = False
                check_observation(record)

    def test_fade_rule_only_accepts_uninterrupted_matched_calibration(self):
        rows = blank()["weston"]["frames"]
        for row in rows:
            row["output"] = {"status": 0, "window": 45, "x": 15, "y": 10,
                             "sha256": white_digest(), "difference": dict(row["difference"])}
        initial = copy.deepcopy(rows[0])
        initial["seq"] -= 1
        initial["output"].update(sha256="b" * 64, difference={
            "changed": 3, "fourth": 0, "inner": 3, "bounds": [400, 250, 401, 251],
        })
        self.assertEqual(settled_from([initial, *rows], white_digest()), 1)
        for bad in ([], [initial], rows[:2], [*rows, initial], [*rows, initial, *rows]):
            with self.assertRaises(ValueError):
                settled_from(bad, white_digest())
        initial["output"]["status"] = 3
        with self.assertRaises(ValueError):
            settled_from([initial, *rows], white_digest())

    def test_desktop_must_independently_agree_for_every_sample(self):
        report = blank()
        observation = report["weston"]
        for row in observation["frames"]:
            row["output"] = {"status": 0, "window": 45, "x": 640, "y": 400,
                             "sha256": white_digest(), "difference": dict(row["difference"])}
        observation["outputBlank"] = True
        check_observation(report)
        for field, value in (("window", 0), ("window", 46), ("x", 641), ("y", 401), ("x", True),
                             ("x", 639), ("status", 3), ("status", 7), ("sha256", None),
                             ("difference", None), ("sha256", "b" * 64)):
            with self.subTest(field=field, value=value):
                changed = copy.deepcopy(report)
                changed["weston"]["frames"][1]["output"][field] = value
                with self.assertRaises(ValueError):
                    check_observation(changed)
        mismatch = observation["frames"][0]["output"]
        mismatch.update(sha256="b" * 64, difference={
            "changed": 3, "fourth": 0, "inner": 3, "bounds": [400, 250, 401, 251],
        })
        with self.assertRaises(ValueError):
            check_observation(report)
        observation["outputBlank"] = False
        check_observation(report)
        self.assertTrue(observation["consistentBlank"])

    def test_no_stale_or_incomplete_owner(self):
        for change in ("no-browser", "extra-browser", "no-blank", "unknown-image", "missing", "error"):
            r = blank()
            if change == "no-browser":
                r["samples"][2]["roles"].clear()
            elif change == "extra-browser":
                r["samples"][1]["roles"] *= 2
            elif change == "no-blank":
                r["events"].remove("blank")
            elif change == "unknown-image":
                r["samples"][0]["roles"][0]["imageKnown"] = False
            elif change == "missing":
                r["weston"]["frames"].pop()
            else:
                r["weston"]["error"] = "lost"
            with self.subTest(change=change):
                self.assertFalse(assess(r))

    def test_receipt_requires_original_compositor_and_typed_fields(self):
        for delta in ({"compositorPid": 583}, {"compositorStart": 34},
                      {"tool": {}}, {"version": True}, {"consistentBlank": 1}):
            r = blank()
            r["weston"].update(delta)
            with self.assertRaises(ValueError):
                check_observation(r)
        r = blank()
        r["weston"]["frames"][0]["main"] = True
        with self.assertRaises(ValueError):
            check_observation(r)


@unittest.skipUnless(sys.platform == "linux", "Linux file descriptors")
class Transport(unittest.TestCase):
    def test_calibration_keeps_owner_alive_until_recording_stops(self):
        with tempfile.TemporaryDirectory() as work, patch("weston_monitor.subprocess.Popen") as spawn:
            monitor = Monitor(Path(work), Path("test.so"), Path("client"), {})
            self.addCleanup(monitor.close)
            monitor.connection = monitor.listener
            child = spawn.return_value.__enter__.return_value
            child.poll.return_value = None
            child.returncode = 0
            stopped = []

            def collect(launcher, done):
                self.assertEqual(launcher, child.pid)
                monitor.record["frames"] = [{}] * 9
                if done.wait(timeout=2):
                    stopped.append(True)

            def communicate(input, timeout):
                self.assertEqual(input, b"\n")
                self.assertEqual(stopped, [True])
                return b"", b""

            monitor.collect = collect
            child.communicate.side_effect = communicate
            self.assertEqual(monitor.run(["/opt/test-client"], {}, client=True).returncode, 0)

    def test_only_authenticated_seat_readiness_precedes_capture(self):
        a, b = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        with a, b, tempfile.TemporaryFile() as extra:
            b.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
            ok = struct.pack("=2I", 0x42563201, 3)
            a.sendall(ok)
            self.assertEqual(seat_ready(b, os.getpid()), 3)
            for data, peer in ((ok, os.getpid() + 1), (ok + b"x", os.getpid()),
                               (b"invalid!", os.getpid()),
                               (struct.pack("=2I", 0x42563201, 2), os.getpid()),
                               (struct.pack("=2I", 0x42563201, 601), os.getpid())):
                a.sendall(data)
                with self.assertRaises(ValueError):
                    seat_ready(b, peer)
            before = set(os.listdir("/proc/self/fd"))
            socket.send_fds(a, [ok], [extra.fileno()])
            with self.assertRaises(ValueError):
                seat_ready(b, os.getpid())
            self.assertEqual(set(os.listdir("/proc/self/fd")), before)

    def test_only_fixed_sealed_frame_is_accepted(self):
        import fcntl
        with ExitStack() as stack:
            fd = os.memfd_create("test-frame", os.MFD_CLOEXEC | os.MFD_ALLOW_SEALING)
            stack.callback(os.close, fd)
            os.write(fd, b"\xff" * (800 * 500 * 4))
            with self.assertRaises(ValueError):
                frame_digest(fd)
            fcntl.fcntl(fd, getattr(fcntl, "F_ADD_SEALS", 1033), 15)
            self.assertEqual(frame_digest(fd), white_digest())
            other = os.memfd_create("short", os.MFD_CLOEXEC | os.MFD_ALLOW_SEALING)
            stack.callback(os.close, other)
            fcntl.fcntl(other, getattr(fcntl, "F_ADD_SEALS", 1033), 15)
            with self.assertRaises(ValueError):
                frame_digest(other)

    def test_bad_packet_does_not_leak_file_handles(self):
        with ExitStack() as resources:
            a, b = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
            resources.enter_context(a)
            resources.enter_context(b)
            fd = resources.enter_context(tempfile.TemporaryFile())
            before = set(os.listdir("/proc/self/fd"))
            for count in (0, 1, 2, 3, 6):
                socket.send_fds(a, [b"invalid"], [fd.fileno()] * count)
                with self.assertRaises(ValueError):
                    receive(b, os.getpid(), 0, Path("/unused"))
                self.assertEqual(set(os.listdir("/proc/self/fd")), before)

    def test_parent_or_unrelated_process_is_rejected(self):
        fd = os.pidfd_open(os.getpid())
        try:
            with self.assertRaises(ValueError):
                check_process(fd, os.getpid(), Path("/proc/self/exe").resolve())
        finally:
            os.close(fd)


if __name__ == "__main__":
    unittest.main()
