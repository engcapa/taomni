"""A restarted QA application can be behind a private desktop window."""
import base64
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from PIL import Image

from native_webdriver_transport import WebDriverError
from tauri_webdriver import NativeSession


def frame():
    data = BytesIO()
    Image.new("RGB", (640, 480), "#fffefe").save(data, format="PNG")
    return data.getvalue()


class WindowsRestoreScreenshot(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.target = Path(root.name) / "evidence.png"
        self.session = NativeSession("http://127.0.0.1:9999", Path(root.name) / "taomni.exe")
        self.session.session_id = "original"
        self.session.transport = "Taomni QA WebView bridge"
        self.session.request = Mock()

    def capture(self):
        with patch("tauri_webdriver.platform.system", return_value="Windows"), \
                patch("PIL.ImageGrab.grab", side_effect=AssertionError("desktop access forbidden")) as grab:
            result = self.session.screenshot(self.target)
            grab.assert_not_called()
            return result

    def test_original_and_restarted_sessions_bind_the_current_webview(self):
        png = frame()
        self.session.request.return_value = base64.b64encode(png).decode("ascii")
        for session_id in ("original", "restarted"):
            self.session.session_id = session_id
            self.assertEqual(self.capture(), str(self.target))
            self.session.request.assert_called_with("GET", f"/session/{session_id}/screenshot")
            self.assertEqual(self.target.read_bytes(), png)
            info = json.loads(self.target.with_suffix(".png.metadata.json").read_text(encoding="utf-8"))
            self.assertEqual(info["actor"], "WebView2.CapturePreview")
            self.assertEqual(info["capture_kind"], "webview")
            self.assertIs(info["screen_recording_required"], False)

    def test_missing_snapshot_never_uses_the_desktop_or_writes_a_placeholder(self):
        self.session.request.side_effect = WebDriverError("no owned WebView")
        with self.assertRaisesRegex(WebDriverError, "no owned WebView"):
            self.capture()
        self.assertFalse(self.target.exists())
        self.assertFalse(self.target.with_suffix(".png.metadata.json").exists())

    def test_invalid_frames_are_rejected_before_creating_artifacts(self):
        for value in ("@", "", base64.b64encode(b"plain").decode(),
                      base64.b64encode(frame()[:40]).decode()):
            self.session.request.return_value = value
            with self.subTest(value=value), self.assertRaises(WebDriverError):
                self.capture()
            self.assertFalse(self.target.exists())
            self.assertFalse(self.target.with_suffix(".png.metadata.json").exists())


if __name__ == "__main__":
    unittest.main()
