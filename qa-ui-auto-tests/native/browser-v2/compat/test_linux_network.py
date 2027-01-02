"""Run the installed engine's TAP setup in fresh, unconnected namespaces."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from runtime import MODULE


@unittest.skipUnless(sys.platform == "linux" and os.getenv("TAOMNI_QA_TAP_USERNS") == "1",
                     "requires private user and network namespaces, IPv6 and TAP")
class LinuxNetworkTests(unittest.TestCase):
    def test_first_route_after_tap_transfer(self):
        native = MODULE / "native"
        with tempfile.TemporaryDirectory() as folder:
            binary = Path(folder) / "check-link"
            subprocess.run([
                "c++", "-std=c++20", "-DTAO_LINUX_RELEASE_RELAY", "-DTAO_POSIX_RELEASE",
                "-Wall", "-Wextra", "-Werror", "-O2", "-UNDEBUG", "-I", native,
                Path(__file__).with_name("linux_network_test.cc"), native / "linux/isolation.cc",
                "-o", binary,
            ], check=True, timeout=60)
            for mode in ("dual", "ipv4"):
                with self.subTest(mode=mode):
                    subprocess.run(["unshare", "--map-root-user", "--net", binary, mode,
                                    str(os.stat("/proc/self/ns/net").st_ino)],
                                   check=True, cwd=folder, timeout=10)
