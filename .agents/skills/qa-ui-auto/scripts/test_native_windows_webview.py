"""Exercise the independent WebView2 binding with synthetic windows and TCP tables."""
from pathlib import Path, PureWindowsPath
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

from native_build import QA_APP_ID
import native_windows_shutdown as shutdown
import native_windows_webview as webview
from qa_ui_auto.browser_core_windows import descendants
from qa_ui_auto.steps import StepError


DRIVER = PureWindowsPath(r"C:\qa\tools\msedgedriver.exe")
APP = PureWindowsPath(r"C:\qa\release\taomni.exe")
ROOT = PureWindowsPath(r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\158.0.4370.61\msedgewebview2.exe")
TABLE = [(1, 0, "tauri-driver.exe"), (2, 1, DRIVER.name), (3, 2, APP.name),
         (4, 99, ROOT.name), (5, 4, ROOT.name), (6, 3, "helper.exe"), (7, 1, ROOT.name)]
PORT = 49174
LOCAL = "127.0.0.1"


class HostedWindowsTests(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.report = Path(directory.name).resolve()
        self.marker = self.report / "native-appdata" / QA_APP_ID / "webview/EBWebView/DevToolsActivePort"
        self.marker.parent.mkdir(parents=True)
        self.marker.write_bytes(b"49174\r\n/private-path")
        self.driver = SimpleNamespace(proc=SimpleNamespace(pid=1, poll=lambda: None), report_root=self.report)
        self.handles = {}
        self.rows = TABLE.copy()
        self.born = {}
        self.paths = {1: PureWindowsPath(r"C:\qa\tauri-driver.exe"), 2: DRIVER, 3: APP, 4: ROOT}
        self.listeners = [dict(LocalPort=PORT, OwningProcess=4, LocalAddress=LOCAL)]
        self.tcp = {2: {(LOCAL, 41200, LOCAL, PORT)}, 4: {(LOCAL, PORT, LOCAL, 41200)}}
        self.window = self.enterContext(patch.object(webview, "controller_window", return_value=True))
        self.enterContext(patch.object(webview, "windows_listeners", return_value=self.listeners))
        self.enterContext(patch.object(webview, "established", side_effect=self.tcp.get))
        self.enterContext(patch.object(shutdown, "registered_image", return_value=DRIVER))
        self.enterContext(patch.object(shutdown, "verified_parent", side_effect=self.parent))

    def parent(self, driver, rows, pin, expected):
        self.assertIs(driver, self.driver)
        self.assertEqual(expected, DRIVER)
        pin(1)
        pin(2)
        return 2

    def open(self, pid, role):
        self.assertNotIn(pid, self.handles)
        handle = SimpleNamespace(role=role, image=self.paths[pid], pid=pid, created=self.born.get(pid, pid * 10),
                                 close=Mock(), exit_code=Mock(return_value=None))
        self.handles[pid] = handle
        return handle

    def capture(self):
        return shutdown.capture(self.driver, APP, table=lambda: self.rows, open_process=self.open)

    def rejected(self, reason):
        self.handles.clear()
        with self.assertRaisesRegex(RuntimeError, reason):
            self.capture()
        for item in self.handles.values():
            item.close.assert_called_once()

    def test_keeps_live_attestation_and_checks_both_trees_without_waiting_on_the_driver(self):
        owner = self.capture()
        self.assertEqual([item.pid for item in owner.held], [3, 4])
        self.assertEqual(set(self.handles), {1, 2, 3, 4})
        self.handles[1].close.assert_called_once()
        self.handles[2].close.assert_not_called()
        self.assertEqual(descendants(self.rows, 3, {4}, owner.hosted), {4, 5, 6})
        self.window.assert_called_with(3, 4)
        for pid in (3, 4):
            self.handles[pid].exit_code.return_value = 0
        result = owner.wait(SimpleNamespace(deadline=None))
        self.assertEqual(result["process_ids"], [3, 4])
        self.assertEqual((result["application_count"], result["browser_root_count"]), (1, 1))
        owner.close()
        for item in self.handles.values():
            item.close.assert_called_once()

    def test_no_weak_substitute_for_invalid_direct_children_or_stale_creation(self):
        self.rows[3] = (4, 3, ROOT.name)
        self.born[4] = 1
        self.rejected("no attested")
        self.window.assert_not_called()
        self.rows[3] = TABLE[3]
        self.rejected("creation order")
        self.born.clear()
        self.paths[4] = PureWindowsPath(r"C:\unrelated\msedgewebview2.exe")
        self.rejected("image or creation order")

    def test_requires_existing_two_sided_connection_and_a_live_app_controller(self):
        self.window.return_value = False
        self.rejected("controller")
        self.window.return_value = True
        for pid, replacement in [(2, set()), (4, set()), (4, {(LOCAL, PORT, LOCAL, 42000)})]:
            with self.subTest(pid=pid), patch.dict(self.tcp, {pid: replacement}):
                self.rejected("matching EdgeDriver connection")

    def test_rejects_a_replaced_external_ambiguous_or_private_control_endpoint(self):
        self.listeners.append(dict(LocalPort=PORT, OwningProcess=7, LocalAddress=LOCAL))
        self.rejected("one private")
        self.listeners.pop()
        self.listeners[0]["LocalAddress"] = "0.0.0.0"
        self.rejected("one private")
        self.listeners[0]["LocalAddress"] = LOCAL
        self.listeners[0]["OwningProcess"] = 2
        self.rejected("distinct brokered")
        for row in (b"49174", b"0\n", b"80\n", b"99999\n", b"+49174\n", b"49174\n" + b"x" * 1200):
            with self.subTest(length=len(row)):
                self.marker.write_bytes(row)
                self.rejected("WebView2 session port")
        self.marker.unlink()
        self.rejected("Missing the isolated")

    def test_rechecks_the_application_controller_and_port_at_each_census(self):
        owner = self.capture()
        self.addCleanup(owner.close)
        with self.assertRaisesRegex(StepError, "another application"):
            descendants(TABLE, 6, {4}, owner.hosted)
        with self.assertRaisesRegex(StepError, "another application"):
            descendants(TABLE, 3, {4, 5}, owner.hosted)
        with self.assertRaisesRegex(StepError, "roots changed"):
            descendants(TABLE, 3, {4})
        with self.assertRaisesRegex(RuntimeError, "process changed"):
            descendants([(pid, 77 if pid == 4 else parent, name) for pid, parent, name in TABLE], 3, {4}, owner.hosted)
        for parent in (3, 4, 5, 6):
            with self.subTest(parent=parent), self.assertRaisesRegex(StepError, "CEF process"):
                descendants([*TABLE, (42, parent, "taomni-plugin-tao-browser.exe")], 3, {4}, owner.hosted)
        self.window.return_value = False
        with self.assertRaisesRegex(RuntimeError, "controller"):
            descendants(TABLE, 3, {4}, owner.hosted)
        self.window.return_value = True
        self.marker.write_bytes(b"49175\n")
        with self.assertRaisesRegex(RuntimeError, "endpoint changed"):
            descendants(TABLE, 3, {4}, owner.hosted)
        self.handles[2].exit_code.return_value = 0
        with self.assertRaisesRegex(RuntimeError, "process changed"):
            descendants(TABLE, 3, {4}, owner.hosted)
