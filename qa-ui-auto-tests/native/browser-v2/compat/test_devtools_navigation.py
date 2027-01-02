"""Exercise Chromium's frameless DevTools bootstrap authorization."""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import unittest


@unittest.skipIf(sys.platform == "win32", "the local check uses a POSIX C++20 compiler")
class DevToolsNavigationTest(unittest.TestCase):
    def test_only_a_live_launch_can_load_the_bundled_tab_document_once(self):
        source = Path(__file__).with_name("devtools_navigation_test.cc").resolve()
        native = source.parents[4] / "src-tauri/plugins/tao-browser/native"
        with tempfile.TemporaryDirectory() as folder:
            executable = Path(folder) / "test-devtools-navigation"
            compiler = shlex.split(os.environ.get("CXX", "c++"))
            subprocess.run([*compiler, "-std=c++20", "-pthread", "-Wall", "-Wextra", "-Werror",
                            "-O2", "-UNDEBUG", "-I", native, source, "-o", executable],
                           check=True, timeout=60)
            subprocess.run([executable], check=True, timeout=15, cwd=folder)


if __name__ == "__main__":
    unittest.main()
