"""Regression for authenticating DRM ownership before the UID mapping."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from runtime import MODULE


@unittest.skipUnless(sys.platform == "linux", "Linux device metadata")
class RenderNodeTest(unittest.TestCase):
    def test_changed_object_and_untrusted_host_are_denied(self):
        with tempfile.TemporaryDirectory() as folder:
            probe = Path(folder) / "render-node"
            subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-O2", "-UNDEBUG",
                            "-I", MODULE / "native", Path(__file__).with_name("render_node_test.cc"),
                            "-o", probe], check=True, timeout=60)
            subprocess.run([probe], check=True, timeout=15)
