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
