"""EdgeDriver sometimes attaches to the prewarmed screenshot overlay first."""
from pathlib import Path
from unittest import TestCase
from unittest.mock import Mock, patch

from tauri_webdriver import NativeSession, WebDriverError


class WindowsStartupTests(TestCase):
    def setUp(self):
        self.session = NativeSession("http://driver.invalid", Path("taomni.exe"))
        self.session.session_id = "local"
        self.handle = "overlay"
        self.handles = ["overlay", "offline", "main"]
        self.blank = False
        self.navigation = []
        self.switches = []
        self.session.request = Mock(side_effect=self.request)
        self.session.execute = Mock(side_effect=self.execute)

    def request(self, method, endpoint, payload=None):
        if method == "GET" and endpoint.endswith("/window/handles"):
            return self.handles
        if method == "POST" and endpoint.endswith("/window"):
            self.handle = payload["handle"]
            self.switches.append(self.handle)
            return None
        if method == "GET" and endpoint.endswith("/url"):
            return "about:blank" if self.blank else "http://tauri.localhost/"
        if method == "POST" and endpoint.endswith("/url"):
            self.navigation.append((self.handle, payload))
            self.blank = False
            return None
        raise AssertionError("unexpected startup request")

    def execute(self, script):
        self.assertIn("document.readyState", script)
        self.assertIn("#root > *", script)
        if "currentWindow" not in script:
            # All three pages have a React root, even the hidden overlay.
            return True
        if self.handle == "gone":
            raise WebDriverError("no such window")
        if self.handle != "main":
            return "auxiliary"
        return not self.blank

    @patch("tauri_webdriver.platform.system", return_value="Windows")
    def test_an_already_mounted_overlay_is_never_the_startup_context(self, _system):
        self.session.wait_for_app_ready(timeout=1)
        self.assertEqual(self.handle, "main")
        self.assertEqual(self.navigation, [])

    @patch("tauri_webdriver.platform.system", return_value="Windows")
    def test_a_disappearing_auxiliary_does_not_prevent_the_main_window_from_mounting(self, _system):
        self.handles = ["gone", "offline", "main"]
        self.session.wait_for_app_ready(timeout=1)
        self.assertEqual(self.handle, "main")
        self.assertIn("gone", self.switches)
        self.assertEqual(self.navigation, [])

    @patch("tauri_webdriver.platform.system", return_value="Windows")
    def test_a_blank_overlay_is_never_navigated_to_the_main_shell(self, _system):
        self.blank = True
        self.session.wait_for_app_ready(timeout=1)
        self.assertEqual(self.handle, "main")
        self.assertEqual(self.navigation, [("main", {"url": "http://tauri.localhost/"})])

    @patch("tauri_webdriver.platform.system", return_value="Windows")
    def test_an_overlay_without_a_main_window_times_out(self, _system):
        self.handles = ["overlay"]
        with self.assertRaisesRegex(WebDriverError, "main"):
            self.session.wait_for_app_ready(timeout=.08)
        self.assertEqual(self.navigation, [])
