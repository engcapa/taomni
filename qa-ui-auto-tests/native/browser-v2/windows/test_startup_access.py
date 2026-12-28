"""Startup observations operate only on the selected QA child's own thread."""
from pathlib import Path
import sys
import unittest
from unittest.mock import MagicMock, call, patch

if sys.platform == "win32":
    from ctypes import wintypes as w
    import os
    from startup_access import NO_TOKEN, QUERY_THREAD, TOKEN_QUERY, _threads, check_member, sample_thread
    from win_process import Job, kernel
    from job_timeline import JobTimeline


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class StartupAccessTests(unittest.TestCase):
    def setUp(self):
        self.runtime = Path("runtime")

    def test_unrelated_caller_is_rejected_before_thread_or_code_access(self):
        kernel.GetCurrentProcess.restype = w.HANDLE
        with Job() as job, patch("startup_access.validate_runtime"), \
                patch("startup_access.image_name") as image, patch("startup_access._threads") as process:
            with self.assertRaisesRegex(ValueError, "owned QA process"):
                check_member(kernel.GetCurrentProcess(), os.getpid(), job.handle, self.runtime, True)
            image.assert_not_called()
            process.assert_not_called()

    def test_unverified_runtime_is_rejected_before_os_queries(self):
        with patch("startup_access.process_id") as identity, self.assertRaises(ValueError):
            sample_thread(0, 1, 2, self.runtime, False)
        identity.assert_not_called()

    def test_thread_enumeration_checks_pid_and_releases_both_resources_on_failure(self):
        with patch("startup_access.capture", return_value=0) as capture, \
                patch("startup_access.create_marker", return_value=0), \
                patch("startup_access.walk", return_value=0), \
                patch("startup_access.free_snapshot", return_value=0) as snapshot, \
                patch("startup_access.free_marker", return_value=0) as marker:
            with self.assertRaisesRegex(ValueError, "unexpected thread owner"):
                _threads(61, 97)
            self.assertEqual(capture.call_args.args[:3], (61, 0x80, 0))
            marker.assert_called_once()
            snapshot.assert_called_once()

    def test_multiple_or_missing_threads_have_no_effective_token_claim(self):
        with patch("startup_access.check_member"), patch("startup_access._threads") as process, \
                patch("startup_access._winapi.OpenProcess", return_value=40), patch("startup_access.close"), \
                patch("startup_access.open_thread") as thread:
            for ids, state in [([], "gone"), ([12, 13], "multiple")]:
                process.return_value = ids
                self.assertEqual(sample_thread(1, 2, 3, self.runtime, False), {"state": state})
            thread.assert_not_called()

    def test_only_query_and_descriptor_checks_use_a_single_verified_thread(self):
        def fake_token(thread, access, as_self, result):
            self.assertEqual((thread, access, as_self), (50, TOKEN_QUERY, True))
            result._obj.value = 63
            return True

        with patch("startup_access.check_member"), patch("startup_access._threads", return_value=[4]), \
                patch("startup_access._winapi.OpenProcess", return_value=40) as query, \
                patch("startup_access.open_thread", return_value=50) as opened, \
                patch("startup_access.thread_owner", return_value=2), \
                patch("startup_access.thread_query", side_effect=fake_token), \
                patch("startup_access.check_code_descriptors", return_value={".": False}) as check, \
                patch("startup_access.close") as close:
            result = sample_thread(1, 2, 3, self.runtime, True)
            self.assertEqual(result, {"state": "sampled", "rx": {".": False}})
            opened.assert_called_once_with(QUERY_THREAD, False, 4)
            self.assertEqual(check.call_args.args[0].value, 63)
            self.assertEqual(check.call_args.args[1:], (self.runtime, True))
            query.assert_called_once_with(0x0400, False, 2)
            self.assertEqual(close.call_count, 3)
            self.assertEqual(close.call_args_list[-1], call(50))

    def test_recycled_thread_and_missing_token_do_not_infer_primary_access(self):
        with patch("startup_access.check_member"), patch("startup_access._threads", return_value=[4]), \
                patch("startup_access._winapi.OpenProcess", return_value=40), \
                patch("startup_access.open_thread", return_value=50), \
                patch("startup_access.thread_owner", side_effect=[4, 2, 2]), \
                patch("startup_access.thread_query", return_value=False) as token, \
                patch("startup_access.check_code_descriptors") as check, patch("startup_access.close") as close:
            with self.assertRaisesRegex(ValueError, "no longer belongs"):
                sample_thread(1, 2, 3, self.runtime, True)
            token.assert_not_called()
            with patch("startup_access.c.get_last_error", return_value=NO_TOKEN):
                self.assertEqual(sample_thread(1, 2, 3, self.runtime, True), {"state": "no-thread-token"})
            with patch("startup_access.c.get_last_error", return_value=5), self.assertRaises(OSError):
                sample_thread(1, 2, 3, self.runtime, True)
            check.assert_not_called()
            self.assertEqual(close.call_args_list, [call(40), call(50)] * 3)

    def test_diagnostic_failure_does_not_erase_the_primary_token_or_disclose_input(self):
        tracker = JobTimeline(MagicMock(pid=5), self.runtime, 0, {})
        item = {}
        with patch("job_timeline.token_evidence", return_value={"restricted": True}), \
                patch("job_timeline.code_access", return_value={".": False}), \
                patch("job_timeline.process_status", return_value=None), \
                patch("job_timeline.describe", return_value={"role": "gpu-process"}), \
                patch("job_timeline.sample_thread", side_effect=PermissionError("private path")) as sample:
            for _ in range(2):
                tracker._sample(6, 63, item)
            tracker._sample(5, 64, {})
            sample.assert_called_once()
        self.assertEqual(item["startupThread"]["error"], "PermissionError")
        self.assertNotIn("private path", str(item))
        self.assertTrue(item["restricted"])
        self.assertEqual(item["primaryRx"], {".": False})
        self.assertEqual(item["role"], "gpu-process")
