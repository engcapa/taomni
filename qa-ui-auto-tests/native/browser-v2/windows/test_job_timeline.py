"""Windows Job notifications and early callbacks must never stand in for a gate."""
from pathlib import Path
import subprocess
import sys
import time
import unittest
from unittest.mock import MagicMock, patch

if sys.platform == "win32":
    import _winapi
    from engine import BOOTSTRAP, capture_failure, client_error, exercise
    from job_timeline import JobTimeline, SERVICE, open_member, reviewed_switches
    from win_process import Job, CREATE_NO_WINDOW, CREATE_SUSPENDED, assign, checked, close, resume


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class TimelineTests(unittest.TestCase):
    def test_only_classifications_are_retained_and_duplicate_types_fail(self):
        args = ["--type=utility", "--utility-sub-type=" + SERVICE,
                "--service-sandbox-type=network", "--user-data-dir=private", "--handle=do-not-log"]
        self.assertEqual(reviewed_switches(args), {"role": "utility", "service": SERVICE, "sandbox": "network"})
        for switch in ["--no-sandbox", "--service-sandbox-type=none", "--type=utility",
                       "--remote-debugging-port=0", "--disable-web-security"]:
            with self.assertRaises(ValueError):
                reviewed_switches([*args, switch])
        self.assertEqual(reviewed_switches(["--type=browser"]), {"role": "unknown"})
        self.assertEqual(reviewed_switches(["--type=private"]), {"role": "unknown"})
        self.assertEqual(reviewed_switches(["--type=utility", "--utility-sub-type=private"]),
                         {"role": "utility", "service": "unknown", "sandbox": "default"})

    def test_unrelated_process_is_never_inspected_as_a_job_member(self):
        import os
        with Job() as job, self.assertRaisesRegex(ValueError, "member"):
            open_member(job, os.getpid())

    def test_token_and_access_survive_unavailable_command_or_early_exit(self):
        for exit_code in (None, 0xC0000135):
            record = {"expectedNetworkSid": "isolated"}
            job = MagicMock()
            tracker = JobTimeline(job, Path("runtime"), time.monotonic(), record)
            order = []

            def token(handle):
                self.assertEqual(handle, 123)
                order.append("token")
                return {"integrityRid": 4096, "appContainer": True, "containerSid": "isolated"}

            def unavailable(*args):
                order.append("description")
                raise PermissionError("private text")

            with patch("job_timeline.open_member", return_value=123), \
                    patch("job_timeline.token_evidence", side_effect=token), \
                    patch("job_timeline.code_access", return_value={".": False}), \
                    patch("job_timeline.process_status", return_value=exit_code), \
                    patch("job_timeline.describe", side_effect=unavailable):
                tracker._new(71, "job")
            self.assertEqual(order, ["token", "description"] if exit_code is None else ["token"])
            item = tracker.entries[0]
            self.assertTrue(item["expectedContainer"])
            self.assertEqual(item["integrityRid"], 4096)
            self.assertEqual(item["primaryRx"], {".": False})
            self.assertNotIn("private text", str(record))

    def test_an_actual_short_lived_child_preserves_its_own_exit_status(self):
        # A deterministic child, no CEF binary, certificate or external fixture.
        binary = (Path(sys.base_prefix) / "pythonw.exe").resolve(strict=True)
        record = {}
        with Job() as job, patch("job_timeline.EXE", binary.name):
            with JobTimeline(job, binary.parent, time.monotonic(), record):
                command = subprocess.list2cmdline([
                    str(binary), "-I", "-S", "-c", "import time; time.sleep(.15); raise SystemExit(23)",
                ])
                process, thread, pid, _ = _winapi.CreateProcess(
                    str(binary), command, None, None, False, CREATE_SUSPENDED | CREATE_NO_WINDOW,
                    None, str(binary.parent), subprocess.STARTUPINFO(),
                )
                job.pid, job.process = pid, process
                try:
                    checked(assign(job.handle, process))
                    self.assertEqual(resume(thread), 1)
                    self.assertEqual(_winapi.WaitForSingleObject(process, 5000), 0)
                except BaseException:
                    if job.exit_status() is None:
                        _winapi.TerminateProcess(process, 90)
                    raise
                finally:
                    close(thread)
                job.wait_empty()
        timeline = record["jobTimeline"]
        self.assertNotIn("readerError", timeline)
        self.assertEqual(len(timeline["processes"]), 1, timeline)
        child = timeline["processes"][0]
        self.assertEqual(child["pid"], pid)
        self.assertEqual(child["role"], "browser")
        self.assertIn("integrityRid", child)
        self.assertEqual(child["exitCode"], 23)
        self.assertGreaterEqual(child["exitMs"], child["firstMs"])
        self.assertNotIn(str(binary), str(timeline))
        self.assertNotIn("import time", str(timeline))

    def test_early_client_errors_never_receive_a_fixture(self):
        for prefix, line, expected in [
            ([], "initialize-error 10", {"event": "initialize-error", "code": 10}),
            ([], "create-error", {"event": "create-error"}),
            (["profile-ready", "window 123"], "load-error -3", {"event": "load-error", "code": -3, "name": "ERR_ABORTED"}),
            (["profile-ready", "window 123"], "renderer-exit -1073741819", {"event": "renderer-exit", "code": -1073741819}),
        ]:
            with self.subTest(line=line):
                job, pipe = MagicMock(pid=20), MagicMock()
                pipe.receive.return_value = [BOOTSTRAP, *prefix, line]
                record = {"events": []}
                with self.assertRaisesRegex(ValueError, "during starting"):
                    exercise(job, pipe, Path("runtime"), Path("output"), "window", record, time.monotonic())
                self.assertEqual(record["clientError"], {"phase": "starting", **expected})
                self.assertNotIn("blank", record)
                pipe.command.assert_not_called()

    def test_malformed_events_are_rejected_without_recording_their_text(self):
        self.assertIsNone(client_error("load-error -3 private", "loading"))
        with self.assertRaises(ValueError):
            client_error("renderer-exit 4294967295", "loading")
        job, pipe = MagicMock(pid=20), MagicMock()
        pipe.receive.return_value = [BOOTSTRAP, "window 15 private"]
        record = {"events": []}
        with self.assertRaisesRegex(ValueError, "unexpected CEF client event"):
            exercise(job, pipe, Path("runtime"), Path("output"), "window", record, time.monotonic())
        self.assertNotIn("private", str(record))
        pipe.command.assert_not_called()

    def test_unavailable_census_does_not_drop_primary_callback_or_early_exit(self):
        job = MagicMock(pid=20)
        job.members.return_value = {20, 25}
        job.exit_status.return_value = 83
        record = {"clientError": {"event": "load-error", "code": -3}, "passed": False}
        with patch("engine.observe_members", side_effect=PermissionError("private data")):
            capture_failure(job, Path("runtime"), record, time.monotonic())
        self.assertEqual(record["failureSnapshot"]["pids"], [20, 25])
        self.assertEqual(record["failureSnapshot"]["censusError"], "PermissionError")
        self.assertEqual(record["clientError"]["code"], -3)
        self.assertEqual(record["exitCode"], 83)
        self.assertFalse(record["passed"])
        self.assertNotIn("private", str(record))


if __name__ == "__main__":
    unittest.main()
