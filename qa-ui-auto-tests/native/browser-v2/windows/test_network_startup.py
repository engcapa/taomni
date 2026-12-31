"""Test process-local name markers independently of the real signed CEF run."""
from pathlib import Path
import subprocess
import sys
import time
import unittest
from unittest.mock import MagicMock, call, patch

if sys.platform == "win32":
    import _winapi
    import ctypes as c
    import network_startup as stages
    from job_timeline import JobTimeline, NETWORK_MS, SERVICE
    from win_process import Job, CREATE_NO_WINDOW, CREATE_SUSPENDED, assign, checked, close, resume


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class NetworkStartupTests(unittest.TestCase):
    def test_inert_windows_job_records_only_the_two_named_stages(self):
        if stages.description is None:
            self.skipTest("Windows thread descriptions unavailable")
        # Name only our own inert test threads. No CEF, network, external
        # control path or trust operator is involved in this reader test.
        child = """
import ctypes as c, threading, time
k = c.WinDLL("kernel32")
k.GetCurrentThread.restype = c.c_void_p
k.SetThreadDescription.argtypes = [c.c_void_p, c.c_wchar_p]
k.SetThreadDescription.restype = c.c_long
def marker(name):
    # HRESULT success includes the nonzero success code on Windows 11.
    if k.SetThreadDescription(k.GetCurrentThread(), name) < 0:
        raise RuntimeError()
    time.sleep(.55)
threading.Thread(target=marker, args=("Chrome_ChildIOThread",)).start()
threading.Thread(target=marker, args=("unreviewed-name",)).start()
marker("network.CrUtilityMain")
"""
        binary = (Path(sys.base_prefix) / "pythonw.exe").resolve(strict=True)
        command = subprocess.list2cmdline([str(binary), "-I", "-S", "-c", child])
        # Substitute the inert executable and its exact root for this test
        # only. The OS job, PID, image, thread owner and APIs are real.
        with Job() as job, patch("startup_access.EXE", binary.name), \
                patch("startup_access.validate_runtime", side_effect=lambda p: self.assertEqual(p, binary.parent)):
            process, thread, pid, _ = _winapi.CreateProcess(
                str(binary), command, None, None, False, CREATE_SUSPENDED | CREATE_NO_WINDOW,
                None, str(binary.parent), subprocess.STARTUPINFO(),
            )
            job.pid, job.process = pid, process
            try:
                checked(assign(job.handle, process))
                self.assertEqual(job.members(), {pid})
                self.assertEqual(resume(thread), 1)
                result = {}
                deadline = time.monotonic() + 5
                while job.exit_status() is None and time.monotonic() < deadline:
                    result = stages.observe_network_threads(process, pid, job.handle, binary.parent)
                    if result.get("utilityMain") and result.get("childIo"):
                        break
                    time.sleep(.01)
                self.assertEqual(_winapi.WaitForSingleObject(process, 5000), 0)
                self.assertEqual(job.exit_status(), 0)
                self.assertTrue(result.get("utilityMain") and result.get("childIo"), result)
                self.assertGreaterEqual(result["threads"], 2)
                self.assertFalse(result["truncated"])
                for raw in ("network.CrUtilityMain", "Chrome_ChildIOThread", "unreviewed-name", str(binary)):
                    self.assertNotIn(raw, str(result))
            except BaseException:
                if job.exit_status() is None:
                    _winapi.TerminateProcess(process, 90)
                raise
            finally:
                close(thread)
            job.wait_empty()

    def test_process_must_belong_to_the_verified_job_before_and_after_open(self):
        with patch.object(stages, "check_member", side_effect=ValueError("image not verified")), \
                patch.object(stages._winapi, "OpenProcess") as query:
            with self.assertRaisesRegex(ValueError, "not verified"):
                stages.observe_network_threads(1, 2, 3, Path("runtime"))
            query.assert_not_called()
        with patch.object(stages, "check_member", side_effect=[None, ValueError("changed")]), \
                patch.object(stages._winapi, "OpenProcess", return_value=7) as query, \
                patch.object(stages, "thread_ids") as walk, patch.object(stages, "close") as release:
            with self.assertRaisesRegex(ValueError, "changed"):
                stages.observe_network_threads(1, 2, 3, Path("runtime"))
            query.assert_called_once_with(0x400, False, 2)
            walk.assert_not_called()
            release.assert_called_once_with(7)

    def test_no_names_read_from_a_reused_thread_or_retained_from_an_unknown_thread(self):
        with patch.object(stages, "open_thread", return_value=9) as reader, \
                patch.object(stages, "thread_owner", side_effect=[17, 8, 8]), \
                patch.object(stages, "close") as release, patch.object(stages, "local_free") as free, \
                patch.object(stages, "description") as read:
            with self.assertRaisesRegex(ValueError, "changed thread"):
                stages.named_marker(8, 42)
            reader.assert_called_once_with(0x0800, False, 42)
            read.assert_not_called()
            private = c.create_unicode_buffer("network.CrUtilityMain-private")

            def give_name(handle, target):
                c.cast(target, c.POINTER(c.c_void_p))[0] = c.addressof(private)
                return 0

            read.side_effect = give_name
            self.assertIsNone(stages.named_marker(8, 42))
            free.assert_called_once()
            read.side_effect = None
            read.return_value = -1
            with self.assertRaises(OSError):
                stages.named_marker(8, 42)
            self.assertEqual(release.call_args_list, [call(9)] * 3)

    def test_thread_loss_and_sample_limit_are_visible_without_any_unreviewed_label(self):
        with patch.object(stages, "check_member"), patch.object(stages._winapi, "OpenProcess", return_value=4), \
                patch.object(stages, "thread_ids", return_value=range(33)) as ids, \
                patch.object(stages, "named_marker", side_effect=[
                    "utilityMain", PermissionError("private"), "childIo", *([None] * 29)
                ]) as labels, patch.object(stages, "close"):
            snapshot = stages.observe_network_threads(1, 2, 3, Path("runtime"))
        ids.assert_called_once_with(4, 2, 33)
        self.assertEqual(labels.call_count, 32)
        self.assertEqual(snapshot, {"state": "sampled", "threads": 32, "truncated": True,
                                    "unavailable": 1, "utilityMain": True, "childIo": True})

    def _tracker(self, **changes):
        record = {"expectedNetworkSid": "expected"}
        tracker = JobTimeline(MagicMock(pid=1, handle=3), Path("runtime"), 0, record)
        item = {"firstMs": 10, "pid": 2, "role": "utility", "service": SERVICE, "sandbox": "network",
                "integrityRid": 4096, "expectedContainer": True, "appContainer": True, "lpac": True,
                "containerSid": "expected", **changes}
        tracker.pending[2] = (90, item)
        tracker.ms = MagicMock(return_value=10 + NETWORK_MS[0])
        return tracker, item

    def test_no_sampling_of_an_unverified_or_retired_network_process(self):
        with patch("job_timeline.observe_network_threads") as observe, \
                patch("job_timeline.process_status", return_value=0x80000003) as status:
            for change in ({"role": "browser"}, {"service": "unknown"}, {"sandbox": "none"},
                           {"lpac": False}, {"appContainer": False}, {"containerSid": "other"},
                           {"expectedContainer": False}, {"integrityRid": 8192}, {"sampleError": "NoSuchProcess"},
                           {"lpacProbeError": "PermissionError"}, {"exitCode": 0}, {"exitNotice": "exit"}):
                tracker, item = self._tracker(**change)
                self.assertFalse(tracker._follow_network())
                self.assertNotIn("networkStartup", item)
            status.assert_not_called()
            tracker, item = self._tracker()
            self.assertFalse(tracker._follow_network())
            self.assertEqual(item["networkStartup"][0]["state"], "exited")
            self.assertFalse(tracker._follow_network())
            status.assert_called_once()
            observe.assert_not_called()

    def test_bounded_followups_keep_earlier_samples_and_stop_at_both_markers_or_errors(self):
        with patch("job_timeline.process_status", return_value=None), \
                patch("job_timeline.observe_network_threads", return_value={"state": "sampled"}) as observe:
            tracker, item = self._tracker()
            for tick in range(10, 300):
                tracker.ms.return_value = tick
                tracker._follow_network()
            self.assertEqual([row["ms"] - 10 for row in item["networkStartup"]], list(NETWORK_MS))
            self.assertEqual(observe.call_count, len(NETWORK_MS))
            observe.reset_mock()
            observe.side_effect = [{"state": "sampled", "utilityMain": True, "childIo": False},
                                   {"state": "sampled", "utilityMain": True, "childIo": True},
                                   PermissionError("private")]
            tracker, item = self._tracker()
            self.assertTrue(tracker._follow_network())
            tracker.ms.return_value = 20
            self.assertFalse(tracker._follow_network())
            self.assertFalse(tracker._follow_network())
            self.assertFalse(item["networkStartup"][0]["childIo"])
            self.assertTrue(item["networkStartup"][1]["childIo"])
            tracker, item = self._tracker()
            self.assertFalse(tracker._follow_network())
            self.assertNotIn("private", str(item))
            self.assertEqual(item["networkStartup"][0]["state"], "unavailable")
            tracker, item = self._tracker()
            tracker.ms.return_value = 211
            self.assertFalse(tracker._follow_network())
            self.assertNotIn("networkStartup", item)
            self.assertEqual(observe.call_count, 3)
