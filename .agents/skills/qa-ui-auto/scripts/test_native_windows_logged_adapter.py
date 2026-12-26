"""Only the run-owned listener, original executable and real system shell qualify."""
from pathlib import Path, PureWindowsPath
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from native_windows_logged_adapter import listener_owners, registered_image, verified_parent
from native_windows_shutdown import capture

SHELL = PureWindowsPath(r"C:\Windows\System32\cmd.exe")
EDGE = PureWindowsPath(r"D:\tools\msedgedriver.exe")
APP = PureWindowsPath(r"D:\qa\taomni.exe")
ROWS = [(40, 1, "tauri-driver.exe"), (41, 40, "cmd.exe"), (42, 41, "msedgedriver.exe"),
        (43, 42, APP.name), (44, 43, "msedgewebview2.exe")]
D = SimpleNamespace(host="127.0.0.1", port=4444, native_port=4445,
                    proc=SimpleNamespace(pid=40, poll=lambda: None))

def endpoints(*_, launcher=40, adapter=42):
    return [{"LocalAddress": host, "LocalPort": port, "OwningProcess": pid}
            for host in ("127.0.0.1", "::1") for port, pid in ((4444, launcher), (4445, adapter))]


def handles():
    return {pid: SimpleNamespace(pid=pid, role="driver",
                                 image={41: SHELL, 42: EDGE, 43: APP}.get(pid, PureWindowsPath(name)),
                                 created=pid * 10, exit_code=Mock(return_value=None), close=Mock())
            for pid, _, name in ROWS}


class LoggedAdapter(unittest.TestCase):
    def test_wrapper_must_be_the_exact_file_and_body_generated_beside_this_run(self):
        with tempfile.TemporaryDirectory() as td:
            stage = Path(td).resolve()
            tool = stage / "tools" / "msedgedriver.exe"
            tool.parent.mkdir()
            tool.write_bytes(b"test metadata only")
            root = stage / "run-receipts"
            root.mkdir()
            wrapper = stage / "webview-driver.cmd"
            body = f'@echo off\n"{tool}" --verbose "--log-path={stage / "webview-driver.log"}" %*\n'
            wrapper.write_text(body, encoding="utf-8")
            driver = SimpleNamespace(native_driver=str(wrapper), report_root=root, _inherited_path=str(tool.parent))
            lookup = Mock(return_value=str(tool))
            self.assertEqual(registered_image(driver, lookup), PureWindowsPath(str(tool.resolve())))
            lookup.assert_called_once_with("msedgedriver.exe", path=str(tool.parent))
            wrapper.write_text(body + "echo extra command\n", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "does not match"):
                registered_image(driver, lookup)
            driver.native_driver = str(root / "webview-driver.cmd")
            with self.assertRaisesRegex(RuntimeError, "Unrecognized"):
                registered_image(driver, lookup)
            driver.native_driver = str(tool)
            self.assertIsNone(registered_image(driver, lookup))

    def test_canonical_shell_or_direct_adapter_requires_both_stable_listener_owners(self):
        for parent in (40, 41):
            rows = [(p, parent if p == 42 else pp, n) for p, pp, n in ROWS]
            listeners = Mock(side_effect=[endpoints(), endpoints()])
            held = handles()
            self.assertEqual(verified_parent(D, rows, held.__getitem__, EDGE,
                                            listeners=listeners, shell=lambda: SHELL), 42)
            self.assertEqual(listeners.call_count, 2)

    def test_ambiguous_foreign_public_and_disappearing_listeners_are_rejected(self):
        for response in ([], endpoints(launcher=1), endpoints(adapter=40),
                         endpoints() + [{"LocalAddress": "::1", "LocalPort": 4445, "OwningProcess": 51}],
                         [{"LocalAddress": "0.0.0.0", "LocalPort": 4445, "OwningProcess": 42}] + endpoints()):
            with self.subTest(response=response), self.assertRaises(RuntimeError):
                listener_owners(D, lambda _: response)
        with self.assertRaisesRegex(RuntimeError, "identity changed"):
            verified_parent(D, ROWS, handles().__getitem__, EDGE,
                            listeners=Mock(side_effect=[endpoints(), endpoints(adapter=51)]), shell=lambda: SHELL)

    def test_lookalike_shell_nonchild_reused_pid_or_exited_process_cannot_qualify(self):
        for reason in ("shell", "edge", "parent", "recycled", "exited"):
            held = handles()
            rows = list(ROWS)
            if reason == "shell": held[41].image = PureWindowsPath(r"D:\fake\cmd.exe")
            if reason == "edge": held[42].image = PureWindowsPath(r"D:\another\msedgedriver.exe")
            if reason == "parent": rows[1] = (41, 9, "cmd.exe")
            if reason == "recycled": held[41].created = held[42].created + 1
            if reason == "exited": held[42].exit_code.return_value = 0
            with self.subTest(reason=reason), self.assertRaises(RuntimeError):
                verified_parent(D, rows, held.__getitem__, EDGE, listeners=endpoints, shell=lambda: SHELL)

    def test_logged_shell_is_never_an_eligible_application_parent(self):
        for owner, success in ((42, True), (41, False)):
            rows = [(p, owner if p == 43 else pp, n) for p, pp, n in ROWS]
            h = handles()
            def opened(pid, role):
                h[pid].role = role
                return h[pid]
            def check(driver, snapshot, pin, image):
                return verified_parent(driver, snapshot, pin, image, listeners=endpoints, shell=lambda: SHELL)
            with self.subTest(owner=owner), patch("native_windows_shutdown.registered_image", return_value=EDGE), \
                    patch("native_windows_shutdown.verified_parent", side_effect=check):
                if success:
                    cohort = capture(D, APP, table=lambda: rows, open_process=opened)
                    self.assertEqual([p.pid for p in cohort.held], [43,44])
                    cohort.close()
                else:
                    with self.assertRaisesRegex(RuntimeError, "one exact QA application"):
                        capture(D, APP, table=lambda: rows, open_process=opened)
                for pid in (40,41,42): h[pid].close.assert_called_once()
