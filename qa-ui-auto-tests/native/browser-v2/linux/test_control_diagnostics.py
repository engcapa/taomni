"""Fixed, negative-only Chromium launch evidence and bounded reads."""
import os
from pathlib import Path
import tempfile
import unittest

from control import admit
import control_diagnostics as diag
from control_review import review
from test_control_admission import pending
from test_control_review import complete


class Diagnostics(unittest.TestCase):
    def test_counts_are_bounded_and_unrecognized_values_cannot_escape(self):
        data = (b"GPU process launch failed: error_code=3\n"
                b"GPU process exited unexpectedly: exit_code=133\r\n"
                b"GPU process exited unexpectedly: exit_code=133\n"
                b"GPU process exited unexpectedly: exit_code=123456\n"
                b"GPU process exited unexpectedly: exit_code=9 /secret/path\n"
                b"Network service crashed or was terminated, restarting service.\n"
                b"service title: redact-me\n")
        summary = diag.summarize(data)
        self.assertTrue(diag.valid_summary(summary))
        self.assertEqual(summary["events"], {"gpu-launch": 1, "gpu-exit": 4, "network-restart": 1})
        self.assertEqual(summary["codes"], {"gpu-launch": {"3": 1}, "gpu-exit": {"133": 2, "other": 2}})
        for token in ("secret", "123456", "redact-me"):
            self.assertNotIn(token, str(summary))

    def test_late_clean_log_does_not_erase_an_early_failure_or_authorize_a_page(self):
        for host in (True, False):
            for name, error in diag.ERRORS.items():
                result = pending(host)
                result["startupDiagnostics"]["cef"] = diag.summarize(error + b"7\n")
                self.assertFalse(admit(result), name)
                for stage in ("startupDiagnostics", "finalDiagnostics"):
                    row = complete(host)
                    row[stage]["stderr"] = diag.summarize(error)
                    self.assertIn("chromium:" + name, review(row))
        result = pending(True)
        result["startupDiagnostics"]["cef"] = diag.summarize(b"GPU process\n")
        result["samples"][0]["gaps"].append({"stage": "status"})
        self.assertFalse(admit(result))

    def test_sandbox_thread_failure_and_icd_setup_are_distinct_and_bounded(self):
        message = (b"InitializeSandbox() called with multiple threads in process gpu-process. "
                   b"Try waiting for /proc to be updated.\nThreadId=99999 name:sample-thread\n"
                   b"Current process is not mono-threaded! (iterations: 40)\n"
                   b"xcb_connect() failed, error 77\n"
                   b"Error setting CWD for Vulkan layers init. /private/profile\n"
                   b"vkCreateInstance: VK_ERROR_INCOMPATIBLE_DRIVER\n")
        summary = diag.summarize(message)
        self.assertEqual(summary["events"], dict.fromkeys((
            "gpu-sandbox-threads", "sandbox-still-threaded", "angle-xcb-connection",
            "angle-icd-cwd-set", "vulkan-incompatible"), 1))
        self.assertTrue(diag.valid_summary(summary))
        for token in ("99999", "sample-thread", "77", "40", "private", "profile"):
            self.assertNotIn(token, str(summary))
        self.assertNotIn("gpu-sandbox-threads", diag.summarize(
            message.replace(b"process gpu-process", b"process utility"))["events"])

    def test_egl_backend_counts_are_disjoint_and_keep_paths_and_errors_private(self):
        messages = [token + b"EGL_NOT_INITIALIZED, trying next display type" for token in diag.DISPLAY_ERRORS.values()]
        messages += [b"eglInitialize other-backend failed with error secret",
                     b"Could not dlopen native EGL: /not-for-receipts",
                     b"Could not dlopen libGL.so.1: /not-for-receipts"]
        record = diag.summarize(b"\n".join(messages))
        self.assertTrue(diag.valid_summary(record))
        self.assertNotIn("secret", str(record))
        self.assertNotIn("other-backend", str(record))
        self.assertNotIn("not-for-receipts", str(record))
        counts = record["events"]
        for name in (*diag.DISPLAY_ERRORS, "egl-library", "glx-library"):
            self.assertEqual(counts[name], 1)
        self.assertEqual(counts["egl-uninitialized"], len(diag.DISPLAY_ERRORS))
        self.assertEqual(counts["egl"], len(diag.DISPLAY_ERRORS) + 1)
        counts["egl"] -= 2
        self.assertFalse(diag.valid_summary(record))
        del counts["egl"]
        self.assertFalse(diag.valid_summary(record))

    def test_malformed_counts_missing_summary_and_overflow_are_incomplete(self):
        data = diag.summarize(b"a" * (diag.LIMIT + 1))
        self.assertEqual(data["state"], "truncated")
        for value in (None, {}, {"state": "absent"}, data, {"state": "unavailable"},
                      dict(diag.summarize(b""), events={"untrusted": 1}),
                      dict(diag.summarize(b""), tokens=["arbitrary"]),
                      dict(diag.summarize(b""), codes={"gpu-exit": {"9": 2}})):
            result = pending(False)
            result["startupDiagnostics"]["stderr"] = value
            self.assertFalse(admit(result))
        summary = diag.summarize(diag.ERRORS["gpu-exit"] + b"1\n")
        for invalid in ({"2": 2}, {"2": True}, {"256": 1}, {"arbitrary": 1}, {"-1": 1}):
            summary["codes"]["gpu-exit"] = invalid
            self.assertFalse(diag.valid_summary(summary))

    def test_snapshot_does_not_seek_the_child_descriptor_or_follow_an_alias(self):
        with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryFile() as stream:
            root = Path(folder)
            path = root / "cef.log"
            stream.write(b"GPU process\n")
            stream.flush()
            position = stream.tell()
            first = diag.snapshot(stream, path)
            self.assertEqual(stream.tell(), position)
            self.assertEqual(diag.tokens(first), ["GPU process"])
            self.assertEqual(first["cef"], {"state": "absent"})
            self.assertFalse(diag.refusals(first))
            path.write_bytes(b"FATAL: chromium\n")
            self.assertIn("chromium:fatal", diag.refusals(diag.snapshot(stream, path)))
            os.link(path, root / "other")
            self.assertIn("diagnostic-gap", diag.refusals(diag.snapshot(stream, path)))
            path.unlink()
            path.symlink_to(root / "other")
            self.assertIn("diagnostic-gap", diag.refusals(diag.snapshot(stream, path)))
            path.unlink()
            os.mkfifo(path)
            self.assertIn("diagnostic-gap", diag.refusals(diag.snapshot(stream, path)))
