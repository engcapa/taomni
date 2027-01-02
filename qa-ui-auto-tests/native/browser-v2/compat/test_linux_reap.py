"""Exit status one is only a diagnostic, never proof of an audited broker."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from runtime import MODULE


@unittest.skipUnless(sys.platform == "linux" and os.getuid() != 0, "Requires a non-root Linux user")
class LinuxReaperTests(unittest.TestCase):
    def test_unwitnessed_child_is_fatal_in_both_builds(self):
        with tempfile.TemporaryDirectory() as folder:
            binary = Path(folder) / "reap"
            for comparison in (False, True):
                flags = ["-DTAO_QA_REAP_EVIDENCE"] if comparison else []
                subprocess.run([
                    "c++", "-std=c++20", "-DTAO_LINUX_RELEASE_RELAY", "-DTAO_POSIX_RELEASE",
                    "-Wall", "-Wextra", "-Werror", "-O2", *flags, "-I", MODULE / "native",
                    Path(__file__).with_name("linux_reap_test.cc"), "-o", binary,
                ], timeout=60, check=True)
                for trial in ("one", "nonzero"):
                    with self.subTest(comparison=comparison, trial=trial):
                        result = subprocess.run([binary, trial], capture_output=True, timeout=6)
                        self.assertEqual(result.returncode, 105)
                        self.assertEqual(result.stdout, b"")
                        marker = f"tao-reap:{trial}\n".encode("ascii")
                        self.assertEqual(result.stderr, marker if comparison else b"")
