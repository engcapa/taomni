"""No test can supply a PID, a destructive command or a close target."""
from __future__ import annotations

from pathlib import Path
import os
import socket
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import native_wayland_reports as reports


def actor(seq, title="Taomni", focused=True):
    return {"pid": 33, "title": title, "normal": True, "visible": True, "minimized": False,
            "focused": focused, "wayland": True, "sequence": seq,
            "frame": {"x": 70, "y": 50, "width": 1280, "height": 837}}


def desktop():
    return {"windows": [actor(11), actor(13, "HTML", False), {**actor(30), "pid": 51}],
            "modal_count": 0, "overview": False, "starting_up": False}


class Desktop(unittest.TestCase):
    def test_exact_application_only(self):
        result = reports.inventory(desktop(), 33)
        self.assertEqual([w["sequence"] for w in result], [11, 13])
        self.assertEqual([w["pid"] for w in result], [33, 33])

    def test_uncertain_desktop_or_foreign_surface_is_rejected(self):
        for change in ({"overview": True}, {"modal_count": 1}, {"starting_up": True}):
            with self.assertRaises(ValueError):
                reports.inventory({**desktop(), **change}, 33)
        for change in ({"sequence": None}, {"wayland": False}, {"visible": False},
                       {"normal": False}, {"minimized": True}):
            view = desktop()
            view["windows"][0].update(change)
            with self.assertRaises(ValueError):
                reports.inventory(view, 33)


@unittest.skipUnless(sys.platform == "linux", "private Linux desktop")
class Identity(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.agent = socket.socket(socket.AF_UNIX)
        self.addCleanup(self.agent.close)
        self.agent.bind(str(self.root / "input.sock"))
        self.display = socket.socket(socket.AF_UNIX)
        self.addCleanup(self.display.close)
        self.display.bind(str(self.root / "wayland-qa"))
        env = patch.dict(os.environ, {"GDK_BACKEND": "wayland", "WAYLAND_DISPLAY": "wayland-qa",
                         "XDG_SESSION_TYPE": "wayland", "XDG_RUNTIME_DIR": str(self.root),
                         "QA_WAYLAND_INPUT_SOCKET": str(self.root / "input.sock")}, clear=True)
        env.start()
        self.addCleanup(env.stop)
        self.main = {"title": "Taomni", "width": 1280, "height": 837, "focused": True,
                     "label": "main", "buttons": 1}
        self.case = self.root / "TC-BV2-OFFLINE-RESTART-001"
        self.case.mkdir()
        profile = self.root / "native-appdata"
        profile.mkdir()
        self.report = SimpleNamespace(case_dir=self.case, location="detached", main="main-view",
                                      target="child-view")
        self.session = Mock(application=self.root / "taomni")
        self.session._window_focus.data_home = str(profile)
        self.session.endpoint.side_effect = lambda s: s
        self.session.request.side_effect = lambda method, *_: "main-view" if method == "GET" else self.main
        self.rows = reports.inventory(desktop(), 33)
        self.processes = {33: "991"}
        self.roles = {"taomni", "WebKitWebProcess", "WebKitNetworkProcess"}

    def close(self, *, owners=(33, 33), snapshots=None, roles=None):
        with patch("native_window_close_x11.owned_application_pid", side_effect=owners), \
                patch("qa_ui_auto.offline_report_linux._roles", side_effect=roles or [self.roles] * 2), \
                patch("qa_ui_auto.wayland.command", side_effect=snapshots or [self.rows] * 2):
            return reports.close_main(self.session, self.processes, self.report)

    def test_only_the_two_owned_desktop_sockets_are_supported(self):
        self.assertTrue(reports.supported())
        for key, value in (("GDK_BACKEND", "x11"), ("DISPLAY", ":99"), ("XAUTHORITY", "/tmp/auth"),
                           ("QA_WAYLAND_INPUT_SOCKET", str(self.root / "wrong")), ("WAYLAND_DISPLAY", "other"),
                           ("XDG_SESSION_TYPE", "x11"), ("WAYLAND_SOCKET", "3")):
            with patch.dict(os.environ, {key: value}):
                self.assertFalse(reports.supported())
        (self.root / "input.sock").unlink()
        (self.root / "input.sock").symlink_to(self.root / "wayland-qa")
        self.assertFalse(reports.supported())

    def test_real_main_control_activated_and_clicked_exactly_once(self):
        result = self.close()
        self.assertEqual(result["window_id"], 11)
        self.assertEqual(result["pid"], 33)
        self.assertEqual(result["ownedWindows"], 2)
        self.assertTrue(result["matchedMain"] and result["webKitStorageObserved"])
        self.session.activate_wayland_window.assert_called_once()
        self.session.click.assert_called_once_with('[data-testid="window-close"]')

    def test_does_not_close_a_changed_or_ambiguous_target(self):
        for altered in (self.rows[:1], self.rows + self.rows[:1],
                        [self.rows[0], {**self.rows[1], "title": "Taomni"}],
                        [self.rows[0], {**self.rows[1], "sequence": 11}],
                        [{**self.rows[0], "focused": False}, self.rows[1]],
                        [{**self.rows[0], "sequence": 25}, self.rows[1]],
                        [{**self.rows[0], "pid": 67}, self.rows[1]]):
            with self.assertRaises(ValueError):
                self.close(snapshots=[self.rows, altered])
        with self.assertRaises(ValueError):
            self.close(owners=(33, 34))
        with self.assertRaises(ValueError):
            self.close(roles=[self.roles, set()])
        self.session.click.assert_not_called()

    def test_changed_app_bounds_label_profile_or_header_is_not_accepted(self):
        for change in ({"title": "HTML"}, {"width": 1100}, {"height": 720}, {"focused": False},
                       {"label": "html-preview-other"}, {"buttons": 0}, {"buttons": 2}):
            with patch.dict(self.main, change), self.assertRaises(ValueError):
                self.close()
        self.session._window_focus.data_home = str(self.root)
        with self.assertRaises(ValueError):
            self.close()
        self.session.click.assert_not_called()


if __name__ == "__main__":
    unittest.main()
