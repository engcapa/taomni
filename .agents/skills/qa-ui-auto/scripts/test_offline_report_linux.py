"""Read-only process fixtures and controlled X11 replies. Never operate the desktop."""
from __future__ import annotations

from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase, main
from unittest.mock import Mock, patch

from qa_ui_auto import offline_report_linux as linux
from qa_ui_auto.steps import StepError


class ReportOwner(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        proc = Path(tmp.name)
        self.proc = proc
        self.pids = {}
        for i, name in enumerate(["taomni", "WebKitWebProcess", "WebKitNetworkProcess"], 100):
            folder = proc / str(i)
            folder.mkdir()
            (proc / name).touch()
            (folder / "exe").symlink_to(proc / name)
            self.pids[i] = str(1000 + i)
            fields = ["S", "1", "99"] + ["0"] * 16 + [self.pids[i]]
            (folder / "stat").write_text(f"{i} (app) " + " ".join(fields))
        self.report = SimpleNamespace(main="web-main", location="detached")
        self.session = SimpleNamespace(application=proc / "taomni", endpoint=lambda x: x)
        self.main = {"x": 1, "y": 5, "width": 1001, "height": 690}
        self.child = {**self.main, "x": 2}
        self.session.request = Mock(side_effect=self.request)
        self.ids = [("0xff", 100), ("0x75", 200), ("0xa1", 100)]
        self.clients = {"0xa1": self.main, "0xff": self.child}

    def request(self, method, path, args=None):
        if method == "GET":
            self.assertEqual(path, "/window")
            return self.report.main
        self.assertEqual((method, path, args["args"]), ("POST", "/execute/async", []))
        return self.main

    def test_live_webkit_and_unchanged_birth_id_are_required(self):
        self.assertIn("taomni", linux._roles(self.pids, self.proc))
        for processes in ({}, {100: "1100", 101: "1101"}, {**self.pids, 101: "1102"}):
            with self.assertRaises(StepError):
                linux._roles(processes, self.proc)

    def invoke(self, *, owners=(100, 100), views=None):
        command = Mock()
        with patch.object(linux, "owned_application_pid", side_effect=owners), \
             patch.object(linux, "managed_windows", side_effect=views or [self.ids, self.ids]), \
             patch.object(linux, "read", side_effect=lambda xid: dict(self.clients[xid])), \
             patch.object(linux, "_roles", return_value={"taomni", "WebKitWebProcess", "WebKitNetworkProcess"}), \
             patch.object(linux.subprocess, "run", command):
            self.command = command
            return linux.close_main(self.session, self.pids, self.report)

    def test_match_twice_and_only_close_main(self):
        result = self.invoke(views=[self.ids, self.ids[::-1]])
        self.assertEqual(result["ownedWindows"], 2)
        self.assertEqual(result["window_id"], "0xa1")
        self.command.assert_called_once_with(["wmctrl", "-ic", "0xa1"], capture_output=True,
                                             text=True, check=True, timeout=5)
        self.report.location = "main"
        self.ids = self.ids[1:]
        self.assertTrue(self.invoke()["matchedMain"])

    def test_ambiguous_geometry_or_changed_owner_never_sends_input(self):
        for args in ({"owners": (100, 101)}, {"views": [self.ids, self.ids[1:]]},
                     {"views": [self.ids + [("0xa1", 100)]]}):
            with self.assertRaises(StepError):
                self.invoke(**args)
            self.command.assert_not_called()
        self.clients["0xff"] = self.main
        with self.assertRaisesRegex(StepError, "unique"):
            self.invoke()
        self.command.assert_not_called()

    def test_wrong_label_stale_handle_or_malformed_bounds_never_send_input(self):
        for replies in ([None], [self.main, "other"], [self.main, "web-main", self.child],
                        [{**self.main, "height": False}], [{**self.main, "width": 0}]):
            self.session.request.side_effect = replies
            with self.assertRaises(StepError):
                self.invoke()
            self.command.assert_not_called()


if __name__ == "__main__":
    main()
