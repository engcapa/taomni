"""Verify a resumed CEF download remains bound across fresh callback wrappers."""
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import unittest


class DownloadRangeOwnerTest(unittest.TestCase):
    def test_only_the_original_clients_read_only_request_can_stream(self):
        source = Path(__file__).with_name("download_range_owner_test.cc").resolve()
        native = source.parents[4] / "src-tauri/plugins/tao-browser/native"
        with tempfile.TemporaryDirectory() as folder:
            if os.name == "nt":
                exe = Path(folder) / "test-range.exe"
                args = ["cl.exe", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX",
                        "/UNDEBUG", f"/I{native}", source, f"/Fe:{exe}"]
            else:
                exe = Path(folder) / "test-range"
                args = [*shlex.split(os.environ.get("CXX", "c++")), "-std=c++20", "-Wall",
                        "-Wextra", "-Werror", "-UNDEBUG", "-I", native, source, "-o", exe]
            subprocess.run(args, check=True, cwd=folder, timeout=60)
            subprocess.run([exe], check=True, cwd=folder, timeout=15)
