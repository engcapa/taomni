"""Build the native media gate twice and exercise its platform boundary."""
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import unittest


class CapturePolicyTest(unittest.TestCase):
    def test_platform_and_comparison_capture(self):
        source = Path(__file__).with_name("capture_policy_test.cc").resolve()
        native = source.parents[4] / "src-tauri/plugins/tao-browser/native"
        with tempfile.TemporaryDirectory() as folder:
            headers = Path(folder) / "include"
            headers.mkdir()
            # The actual command line double lives beside the platform spies.
            (headers / "cef_command_line.h").write_text("", encoding="ascii")
            (headers / "cef_permission_handler.h").write_text(
                "constexpr int CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE = 1;\n"
                "constexpr int CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE = 2;\n"
                "constexpr int CEF_MEDIA_PERMISSION_DESKTOP_AUDIO_CAPTURE = 4;\n"
                "constexpr int CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE = 8;\n", encoding="ascii")
            for synthetic in (False, True):
                with self.subTest(synthetic=synthetic):
                    name = "synthetic" if synthetic else "ordinary"
                    if os.name == "nt":
                        executable = Path(folder) / (name + ".exe")
                        args = ["cl.exe", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX", "/UNDEBUG",
                                "/I.", f"/I{native}", source, f"/Fe:{executable}"]
                        if synthetic:
                            args.append("/DTAO_QA_MEDIA_SOURCE")
                    else:
                        executable = Path(folder) / name
                        args = [*shlex.split(os.environ.get("CXX", "c++")), "-std=c++20", "-Wall", "-Wextra",
                                "-Werror", "-UNDEBUG", "-I.", "-I", native, source, "-o", executable]
                        if synthetic:
                            args.append("-DTAO_QA_MEDIA_SOURCE")
                    subprocess.run(args, cwd=folder, check=True, timeout=60)
                    subprocess.run([executable], cwd=folder, check=True, timeout=10)


if __name__ == "__main__":
    unittest.main()
