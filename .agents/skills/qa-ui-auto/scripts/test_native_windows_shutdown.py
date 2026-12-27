"""Process-identity and normal-exit contracts; no other process is controlled."""
from pathlib import PureWindowsPath
from types import SimpleNamespace
import subprocess
import sys
import unittest

from native_application_shutdown import ApplicationShutdownTimeout
from native_windows_shutdown import Process, capture

APP = PureWindowsPath(r"C:\owned\Taomni QA.exe")
DRIVER = SimpleNamespace(proc=SimpleNamespace(pid=7, poll=lambda: None))
SESSION = SimpleNamespace(deadline=None)
ROWS = [(7, 1, "tauri-driver.exe"), (8, 7, "msedgedriver.exe"),
        (9, 8, APP.name), (10, 9, "msedgewebview2.exe")]


class Fake:
    def __init__(self, pid, role, image, birth):
        self.pid, self.role = pid, role
        self.image, self.created = PureWindowsPath(image), birth
        self.code, self.closed = None, False

    def exit_code(self, timeout):
        return self.code

    def close(self):
        self.closed = True


class WindowsShutdown(unittest.TestCase):
    def prepare(self, rows=ROWS, paths=None, born=None):
        paths, born = paths or {}, born or {}
        handles = {}
        def open_process(pid, role):
            image = paths.get(pid, APP if role == "application" else next(row[2] for row in rows if row[0] == pid))
            handles[pid] = Fake(pid, role, image, born.get(pid, pid * 100))
            return handles[pid]
        return handles, lambda: capture(DRIVER, APP, table=lambda: rows, open_process=open_process)

    def test_observes_only_pinned_qa_app_and_direct_owned_browser_roots(self):
        rows = ROWS + [(11, 8, APP.name), (12, 1, "msedgewebview2.exe"),
                       (13, 9, "unrelated.exe"), (14, 10, "msedgewebview2.exe"),
                       (15, 9, "msedgewebview2.exe"), (16, 9, "msedgewebview2.exe")]
        handles, collect = self.prepare(rows, paths={11: r"C:\another\Taomni QA.exe"}, born={16: 1})
        cohort = collect()
        self.assertEqual([p.pid for p in cohort.held], [9, 10, 15])
        self.assertTrue(all(handles[p].closed for p in (7, 8, 11, 16)))
        self.assertFalse({12, 13, 14}.intersection(handles))
        for proc in cohort.held:
            proc.code = 0
        receipt = cohort.wait(SESSION)
        self.assertEqual(receipt["process_ids"], [9, 10, 15])
        self.assertEqual((receipt["application_count"], receipt["browser_root_count"]), (1, 2))
        self.assertTrue(receipt["normal_exit"])
        cohort.close()
        self.assertTrue(all(x.closed for x in handles.values()))

    def test_missing_or_ambiguous_app_and_unowned_or_recycled_engine_fail_before_close(self):
        for rows, paths, born in [
                (ROWS[1:], {}, {}), (ROWS, {9: "C:\\unrelated.exe"}, {}),
                (ROWS + [(13, 8, APP.name)], {}, {}),
                (ROWS[:3], {}, {}), (ROWS, {}, {10: 1}), (ROWS, {}, {9: 1})]:
            with self.subTest(rows=rows, paths=paths, born=born):
                handles, collect = self.prepare(rows, paths=paths, born=born)
                with self.assertRaisesRegex(RuntimeError, "owned|exact|attested"):
                    collect()
                self.assertTrue(all(x.closed for x in handles.values()))

    def test_timeout_or_abnormal_exit_is_not_a_clean_restart(self):
        handles, collect = self.prepare()
        cohort = collect()
        handles[9].code = 0
        with self.assertRaises(ApplicationShutdownTimeout) as timeout:
            cohort.wait(SESSION, timeout=0)
        self.assertEqual(timeout.exception.processes, [{"pid": 10, "role": "WebView2 browser root"}])
        handles[10].code = 1
        with self.assertRaisesRegex(RuntimeError, "did not exit normally"):
            cohort.wait(SESSION)
        cohort.close()
        self.assertTrue(all(x.closed for x in handles.values()))

    @unittest.skipUnless(sys.platform == "win32", "actual Windows process object")
    def test_windows_handle_observes_the_same_child_and_its_real_normal_exit(self):
        with subprocess.Popen(
                [sys.executable, "-c", "import sys; sys.stdin.buffer.read(1)"],
                stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as child:
            proc = None
            try:
                proc = Process(child.pid, "owned unit child")
                self.assertEqual(proc.image.name.casefold(), PureWindowsPath(sys.executable).name.casefold())
                self.assertGreater(proc.created, 0)
                self.assertIsNone(proc.exit_code(0))
                child.stdin.write(b"x")
                child.stdin.flush()
                self.assertEqual(proc.exit_code(10), 0)
            finally:
                child.stdin.close()
                if proc:
                    proc.close()
