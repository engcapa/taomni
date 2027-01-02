"""Run the stock EGL preflight and verify its real process boundary."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from runtime import MODULE


@unittest.skipUnless(sys.platform == "linux", "stock Linux GL")
class LinuxEglProbe(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.binary = Path(folder.name) / "egl-probe"
        native = MODULE / "native"
        source = Path(__file__).with_name("egl_probe_test.cc")
        subprocess.run([
            "c++", "-std=c++20", "-DTAO_LINUX_RELEASE_RELAY", "-DTAO_POSIX_RELEASE",
            "-Wall", "-Wextra", "-Werror", "-O2", "-UNDEBUG", "-pthread", "-I", native,
            source, native / "linux/isolation.cc", "-lEGL", "-lGL", "-ldl", "-o", cls.binary
        ], timeout=60, check=True)

    def check(self, *command, backend=None):
        env = dict(os.environ)
        if backend:
            env["GDK_BACKEND"] = backend
        with tempfile.TemporaryDirectory() as private:
            subprocess.run(command, env=env, cwd=private, timeout=15, check=True)

    def test_isolation_worker_detection_timeout_and_exact_reaping(self):
        self.check(self.binary)

    @unittest.skipUnless(os.getenv("TAOMNI_QA_DRM_USERNS") == "1",
                         "requires a real DRM node, TAP and nested namespaces")
    def test_xvfb_never_confers_hardware_even_with_a_real_render_node(self):
        self.check("xvfb-run", "-a", "-n", "615", "-s", "-screen 0 1280x768x24 -nolisten tcp",
                   self.binary, "--software", backend="x11")

    @unittest.skipUnless(os.getenv("TAOMNI_QA_DRM_USERNS") == "1" and os.getenv("TAOMNI_QA_EGL_EXPECTED"),
                         "needs a known driver and an authorized local X11 or Wayland display")
    def test_actual_display_under_browser_isolation(self):
        expected = os.environ["TAOMNI_QA_EGL_EXPECTED"]
        self.assertIn(expected, ("workers", "software", "hardware"))
        backend = os.environ["GDK_BACKEND"]
        self.assertIn(backend, ("x11", "wayland"))
        self.check(self.binary, "--" + expected, backend=backend)
