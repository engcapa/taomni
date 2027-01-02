"""Run the release and comparison bundle selection contract without a live desktop."""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import unittest


@unittest.skipIf(sys.platform == "win32", "the local check uses a POSIX C++20 compiler")
class MacBundleTest(unittest.TestCase):
    def test_release_profile_does_not_replace_the_inner_signed_browser_bundle(self):
        source = Path(__file__).with_name("macos_bundle_test.cc").resolve()
        native = source.parents[4] / "src-tauri/plugins/tao-browser/native"
        with tempfile.TemporaryDirectory() as folder:
            executable = Path(folder) / "test-macos-bundle"
            compiler = shlex.split(os.environ.get("CXX", "c++"))
            subprocess.run([*compiler, "-std=c++20", "-Wall", "-Wextra", "-Werror",
                            "-O2", "-UNDEBUG", "-I", native, source, "-o", executable],
                           check=True, timeout=60)
            subprocess.run([executable], check=True, timeout=15, cwd=folder)

    @unittest.skipUnless(sys.platform == "darwin", "requires Darwin proc_pidfdinfo")
    def test_real_udp_control_blocks_route_every_connected_peer_and_retain_vetoes(self):
        source = Path(__file__).with_name("macos_udp_test.c").resolve()
        native = source.parents[4] / "src-tauri/plugins/tao-browser/native"
        with tempfile.TemporaryDirectory() as folder:
            executable = Path(folder) / "test-macos-udp"
            compiler = shlex.split(os.environ.get("CC", "cc"))
            subprocess.run([*compiler, "-std=gnu11", "-Wall", "-Wextra", "-Werror",
                            "-O2", "-UNDEBUG", "-I", native, source, "-o", executable],
                           check=True, timeout=60)
            subprocess.run([executable], check=True, timeout=15, cwd=folder)


if __name__ == "__main__":
    unittest.main()
