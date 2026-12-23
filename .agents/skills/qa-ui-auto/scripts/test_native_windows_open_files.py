import base64
import os
from pathlib import Path, PurePosixPath
import platform
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from native_windows_open_files import (
    MANIFEST_SWITCH,
    encode_manifest,
    find_csc,
    prepare_open_files_launcher,
)
from tauri_webdriver import NativeSession, WebDriverError


class WindowsOpenFilesLauncherTest(unittest.TestCase):
    def test_encode_manifest_preserves_exact_utf8_paths(self):
        app = Path("/qa/Release/Taomni.exe")
        files = [
            r"C:\Temp\UpperCase.txt",
            r"C:\Temp\打开 100% #1.txt",
            'C:\\Temp\\quote "name"\\',
            "C:\\Temp\\line1\nline2.txt",
        ]
        encoded = encode_manifest(app, files)
        decoded = [
            base64.b64decode(line).decode("utf-8")
            for line in encoded.splitlines()
        ]
        self.assertEqual(decoded, [str(app.resolve()), *files])

    def test_windows_session_uses_launcher_and_keeps_real_application_path(self):
        launcher = Mock(
            executable=Path(r"C:\Temp\taomni-qa-open-files-launcher.exe"),
            switch_arg=MANIFEST_SWITCH + r"C:\Temp\manifest.b64",
        )
        real_app = Path(r"D:\qa\taomni.exe")
        files = [r"D:\qa\alpha.txt", r"D:\qa\打开 100% #1.txt"]
        session = NativeSession("http://driver.invalid", real_app)
        session.request = Mock(return_value={"sessionId": "session-1"})
        session.wait_for_app_ready = Mock()
        session.install_console_hook = Mock()
        with patch("tauri_webdriver.platform.system", return_value="Windows"), \
                patch("tauri_webdriver.prepare_open_files_launcher", return_value=launcher) as prepare, \
                patch.dict(os.environ, {"NEWMOB_DATA_DIR": r"D:\qa\data"}):
            session.start(open_files=files)
        prepare.assert_called_once_with(real_app, files)
        options = session.request.call_args.args[2]["capabilities"]["alwaysMatch"]["tauri:options"]
        self.assertEqual(options["application"], str(launcher.executable))
        self.assertEqual(options["args"], [launcher.switch_arg])
        self.assertEqual(session.application, real_app)
        session.close()
        launcher.cleanup.assert_called_once_with()

    def test_windows_session_cleans_up_launcher_when_start_fails(self):
        launcher = Mock(
            executable=Path(r"C:\Temp\taomni-qa-open-files-launcher.exe"),
            switch_arg=MANIFEST_SWITCH + r"C:\Temp\manifest.b64",
        )
        session = NativeSession("http://driver.invalid", Path(r"D:\qa\taomni.exe"))
        session.request = Mock(side_effect=WebDriverError("boom"))
        with patch("tauri_webdriver.platform.system", return_value="Windows"), \
                patch("tauri_webdriver.prepare_open_files_launcher", return_value=launcher), \
                patch.dict(os.environ, {"NEWMOB_DATA_DIR": r"D:\qa\data"}):
            with self.assertRaisesRegex(WebDriverError, "boom"):
                session.start(open_files=[r"D:\qa\report.pdf"])
        session.close()
        launcher.cleanup.assert_called_once_with()

    def test_linux_session_sends_open_files_directly_without_launcher(self):
        files = ["/tmp/qa/alpha.txt", "/tmp/qa/打开 100% #1.txt"]
        session = NativeSession("http://driver.invalid", Path("/tmp/taomni"))
        session.request = Mock(return_value={"sessionId": "session-1"})
        session.wait_for_app_ready = Mock()
        session.activate_linux_window = Mock()
        session.install_console_hook = Mock()
        with patch("tauri_webdriver.platform.system", return_value="Linux"), \
                patch("tauri_webdriver.Path", PurePosixPath), \
                patch("tauri_webdriver.prepare_open_files_launcher") as prepare:
            session.start(open_files=files)
        prepare.assert_not_called()
        options = session.request.call_args.args[2]["capabilities"]["alwaysMatch"]["tauri:options"]
        self.assertEqual(options["application"], str(Path("/tmp/taomni").resolve()))
        self.assertEqual(options["args"], files)

    def test_bridge_session_still_rejects_open_files(self):
        session = NativeSession("http://driver.invalid", Path("/tmp/taomni"))
        session.transport = "macOS WKWebView bridge"
        with self.assertRaisesRegex(WebDriverError, "require absolute paths and tauri-driver"):
            session.start(open_files=["/tmp/qa/alpha.txt"])

    @unittest.skipUnless(platform.system() == "Windows", "Requires Windows csc.exe")
    def test_compiled_launcher_forwards_exact_positional_args_and_exit_code(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            probe_cs = root / "probe.cs"
            probe_exe = root / "probe.exe"
            output_file = root / "args.json"
            probe_cs.write_text(
                r"""
using System;
using System.IO;
using System.Text;

internal static class Probe {
    private static int Main(string[] args) {
        string outPath = Environment.GetEnvironmentVariable("PROBE_OUT");
        var lines = new string[args.Length];
        for (int i = 0; i < args.Length; i++) {
            lines[i] = Convert.ToBase64String(Encoding.UTF8.GetBytes(args[i]));
        }
        File.WriteAllLines(outPath, lines, Encoding.ASCII);
        return 7;
    }
}
""",
                encoding="utf-8",
            )
            subprocess.run(
                [
                    str(find_csc()),
                    "/nologo",
                    "/target:exe",
                    "/utf8output",
                    f"/out:{probe_exe}",
                    str(probe_cs),
                ],
                check=True,
                capture_output=True,
            )
            expected = [
                str(root / "UpperCase.txt"),
                str(root / "打开 100% #1.txt"),
                r'C:\dir\sub "quoted" dir\\',
                r"C:\trailing\\",
            ]
            launcher = prepare_open_files_launcher(probe_exe, expected)
            try:
                result = subprocess.run(
                    [str(launcher.executable), launcher.switch_arg],
                    env={**os.environ, "PROBE_OUT": str(output_file)},
                    timeout=30,
                )
                self.assertEqual(result.returncode, 7)
                actual = [
                    base64.b64decode(line).decode("utf-8")
                    for line in output_file.read_text(encoding="ascii").splitlines()
                ]
                self.assertEqual(actual, expected)
            finally:
                launcher.cleanup()
                self.assertFalse(launcher.executable.exists())


if __name__ == "__main__":
    unittest.main()
