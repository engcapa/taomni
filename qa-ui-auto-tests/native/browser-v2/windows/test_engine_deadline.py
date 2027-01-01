"""Drive the Windows controller against a fake monotonic clock and inert mocks."""
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

if sys.platform == "win32":
    import engine


@unittest.skipUnless(sys.platform == "win32", "Windows supervisor only")
class DeadlineTests(unittest.TestCase):
    def drive(self, mode="window", *, advance=None, during_load=False, write_error=None, reply=True):
        # Set the elapsed clock at the exact I/O boundary requested by a test.
        # No real Job, HWND, pipe, timer, process or installation is involved.
        self.now = 0.0
        self.commands = []
        self.operations = []
        self.terminal = None

        def tick(point):
            self.operations.append(point)
            if advance and point in advance:
                self.now = advance[point]

        def command(value):
            self.commands.append(value)
            tick("write-" + value.decode())
            if value == write_error:
                raise OSError("write failed")

        hosted = mode.startswith("host-")
        start = (["host-child 102"] if hosted else []) + [
            engine.BOOTSTRAP, "profile-ready", "window 77", "blank",
        ]
        batches = [("startup", start), ("reply", ["heartbeat"] if reply else [])]
        if during_load:
            batches.extend([("pending", []), ("loading-reply", ["heartbeat"])])
        batches.extend([
            ("paint", ["script-ready", "loaded"]),
            ("closing", ["closed"]),
            ("drain", ["shutdown"] + (["host-exit 0"] if hosted else [])),
        ])
        reads = iter(batches)

        def receive(_pid):
            point, lines = next(reads)
            tick(point)
            self.terminal = point
            return lines

        def exit_status():
            if self.terminal == "closing":
                tick("exit")
                return 0
            if self.terminal == "crash":
                tick("crash-exit")
                return 94
            return None

        def crash(_process, _code):
            tick("crash")
            self.terminal = "crash"

        rows = [
            {"role": "browser", "pid": 102, "integrityRid": 8192},
            {"role": "renderer", "pid": 103, "restricted": True, "integrityRid": 0},
            {"role": "gpu-process", "pid": 104, "restricted": True, "integrityRid": 4096},
            {"role": "utility", "pid": 105, "service": engine.SERVICE, "sandbox": "network",
             "integrityRid": 4096, "containerSid": "isolated", "appContainer": True, "lpac": True},
        ]
        history = [{"role": "host", "pid": 101, "integrityRid": 8192}, *rows] if hosted else rows
        job = self.job = MagicMock(pid=101 if hosted else 102)
        job.exit_status.side_effect = exit_status
        job.terminate.side_effect = lambda: tick("terminate")
        job.wait_empty.side_effect = lambda: tick("wait")
        pipe = MagicMock()
        pipe.receive.side_effect = receive
        pipe.command.side_effect = command
        self.record = {"events": [], "mode": mode, "expectedNetworkSid": "isolated", "pid": job.pid,
                       "jobTimeline": {"processes": history}}
        census = iter(("blank", "release", "fixture"))

        def members(*_args):
            tick(next(census))
            return rows

        def frame(*_args):
            tick("frame")
            return True

        clock = SimpleNamespace(monotonic=lambda: self.now, sleep=lambda _: None)
        with patch("engine.time", clock), patch("engine.observe_members", side_effect=members), \
                patch("engine.loaded_libraries", return_value=[]), patch("engine.window_receipt", return_value={}), \
                patch("engine.frame", side_effect=frame), patch("topology.host_receipt", return_value={}), \
                patch.object(engine._winapi, "TerminateProcess", side_effect=crash):
            engine.exercise(job, pipe, Path("runtime"), Path("output"), mode, self.record, 0.0)

    def events(self):
        return [item["event"] for item in self.record["events"]]

    def test_a_heartbeat_at_or_after_the_deadline_can_never_release_the_fixture(self):
        for elapsed in (2.999999, 3.0, 3.001, 12.0):
            with self.subTest(elapsed=elapsed):
                with self.assertRaisesRegex(TimeoutError, "heartbeat"):
                    self.drive(advance={"reply": elapsed})
                self.assertEqual(self.commands, [b"H"])
                self.assertNotIn("release", self.record)
                self.assertNotIn("released", self.events())

    def test_a_silent_peer_and_an_overdue_heartbeat_write_never_authorize_release(self):
        for point in ("reply", "write-H"):
            with self.subTest(point=point):
                with self.assertRaisesRegex(TimeoutError, "heartbeat"):
                    self.drive(advance={point: 3.0}, reply=False)
                self.assertEqual(self.commands, [b"H"])
                self.assertNotIn("released", self.events())
                if point == "write-H":
                    self.assertEqual(self.record["lateCommand"], {"command": "H", "ms": 3000.0})
                    self.assertNotIn("heartbeat-sent", self.events())

    def test_a_valid_reply_near_the_boundary_can_still_release_and_close(self):
        self.drive(advance={"reply": 2.999, "wait": 24.999})
        self.assertEqual(self.commands, [b"H", b"F", b"Q"])
        self.assertEqual(self.record["heartbeatMs"], [2999.0])
        self.assertEqual(self.events()[-1], "normal-exit")

    def test_late_loading_reply_never_admits_paint_or_close(self):
        with self.assertRaisesRegex(TimeoutError, "heartbeat"):
            self.drive(during_load=True, advance={"pending": 1.125, "loading-reply": 4.125})
        self.assertEqual(self.commands, [b"H", b"F", b"H"])
        self.assertNotIn("visible", self.events())

    def test_overdue_startup_census_or_release_census_cannot_send_a_command(self):
        for point, commands in (("startup", []), ("blank", []), ("release", [b"H"])):
            with self.subTest(point=point):
                with self.assertRaisesRegex(TimeoutError, "control timeout"):
                    self.drive(advance={point: 25.0})
                self.assertEqual(self.commands, commands)
                self.assertNotIn("released", self.events())

    def test_timeout_between_paint_and_final_census_cannot_request_successful_close(self):
        for point in ("frame", "fixture"):
            with self.subTest(point=point):
                with self.assertRaisesRegex(TimeoutError, "control timeout"):
                    self.drive(advance={point: 25.0})
                self.assertEqual(self.commands, [b"H", b"F"])
                if point == "frame":
                    self.assertNotIn("visible", self.events())

    def test_a_late_stop_or_drained_exit_cannot_be_a_successful_control(self):
        for mode, point, terminal in (
            ("deny", "terminate", "denied-before-fixture"),
            ("registered-deny", "terminate", "denied-before-fixture"),
            ("host-deny", "terminate", "denied-before-fixture"),
            ("stop", "terminate", "forced-exit"),
            ("host-stop", "terminate", "forced-exit"),
            ("host-crash", "crash", "host-crashed-job-empty"),
            ("host-crash", "wait", "host-crashed-job-empty"),
            ("host-crash", "crash-exit", "host-crashed-job-empty"),
            ("window", "exit", "normal-exit"),
            ("host-window", "drain", "normal-exit"),
            ("window", "wait", "normal-exit"),
        ):
            with self.subTest(mode=mode, point=point):
                with self.assertRaisesRegex(TimeoutError, "control timeout"):
                    self.drive(mode, advance={point: 25.0})
                self.assertNotIn(terminal, self.events())
                if mode.endswith("deny"):
                    self.assertEqual(self.commands, [])

    def test_expired_census_cannot_begin_a_terminal_control(self):
        for mode, point, action in (("deny", "blank", "terminate"), ("stop", "fixture", "terminate"),
                                    ("host-crash", "fixture", "crash")):
            with self.subTest(mode=mode):
                with self.assertRaisesRegex(TimeoutError, "control timeout"):
                    self.drive(mode, advance={point: 25.0})
                self.assertNotIn(action, self.operations)

    def test_write_crossing_the_deadline_records_which_command_completed_but_never_success(self):
        for value, commands in (("H", [b"H"]), ("F", [b"H", b"F"]), ("Q", [b"H", b"F", b"Q"])):
            with self.subTest(value=value):
                with self.assertRaisesRegex(TimeoutError, "control timeout"):
                    self.drive(advance={"write-" + value: 25.0})
                self.assertEqual(self.commands, commands)
                self.assertEqual(self.record["lateCommand"], {"command": value, "ms": 25000.0})
                if value == "F":
                    self.assertNotIn("released", self.events())
                self.assertNotIn("normal-exit", self.events())

    def test_a_failed_write_is_not_reclassified_as_a_completed_late_command(self):
        with self.assertRaisesRegex(OSError, "write failed"):
            self.drive(advance={"write-F": 25.0}, write_error=b"F")
        self.assertNotIn("lateCommand", self.record)
        self.assertNotIn("released", self.events())


if __name__ == "__main__":
    unittest.main()
