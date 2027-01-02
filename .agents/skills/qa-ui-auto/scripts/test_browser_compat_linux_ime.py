"""Exercise the browser's engine selection and readback on isolated Linux desktops."""
import os
from pathlib import PurePosixPath
import subprocess
import unittest
from unittest.mock import Mock, call, patch

from qa_ui_auto.fixtures.browser_compat import input_x11
from qa_ui_auto.steps import StepError


class LinuxBrowserImeTests(unittest.TestCase):
    def setUp(self):
        # The mocked Linux desktop uses POSIX socket addresses even when
        # this test runs in the Windows comparison dependency check.
        self.enterContext(patch.object(input_x11, "Path", PurePosixPath))
        self.backend = object.__new__(input_x11.Backend)
        self.send = Mock()
        self.enterContext(patch.dict(os.environ, {"TAOMNI_QA_BROWSER_IME": "fcitx5"}))
        self.enterContext(patch.object(input_x11.time, "sleep"))
        self.run = self.enterContext(patch.object(input_x11, "run"))
        self.query = self.enterContext(patch("qa_ui_auto.linux_ime.subprocess.check_output"))

    def test_jammy_reads_the_active_context_over_dbus_including_after_restore(self):
        # Jammy has fcitx5-remote -s, but no -n. Start in Pinyin, not the
        # default keyboard, to verify that the actual previous engine survives.
        self.query.side_effect = ["('pinyin',)", "('keyboard-us',)", "('pinyin',)", "('pinyin',)"]
        self.backend.ime(None, self.send)
        self.assertEqual(self.run.call_args_list, [
            call("fcitx5-remote", "-s", engine) for engine in ("keyboard-us", "pinyin", "pinyin")])
        self.assertEqual(self.query.call_count, 4)
        for invocation in self.query.call_args_list:
            self.assertEqual(invocation.args[0], [
                "gdbus", "call", "--session", "--dest", "org.fcitx.Fcitx5",
                "--object-path", "/controller", "--method",
                "org.fcitx.Fcitx.Controller1.CurrentInputMethod"])
        self.assertEqual(self.send.call_args_list, [call(key) for key in "xnihao "])

    def test_unavailable_ambiguous_or_foreign_engine_never_receives_keys(self):
        for reply in (subprocess.CalledProcessError(1, ["gdbus"]), "('keyboard-us', 'pinyin')", "('wbpy',)", "('',)"):
            with self.subTest(reply=reply):
                self.query.side_effect = [reply]
                with self.assertRaises(StepError):
                    self.backend.ime(None, self.send)
                self.run.assert_not_called()
                self.send.assert_not_called()

    def test_selector_exit_success_is_not_an_engine_receipt(self):
        self.query.side_effect = ["('keyboard-us',)"] * 4
        with (patch.object(input_x11.time, "monotonic", side_effect=[0, 1, 4, 5]),
              self.assertRaisesRegex(StepError, "Pinyin input did not activate")):
            self.backend.ime(None, self.send)
        self.send.assert_called_once_with("x")
        self.assertEqual(self.run.call_args_list, [
            call("fcitx5-remote", "-s", engine) for engine in ("keyboard-us", "pinyin", "keyboard-us")])
        self.assertEqual(self.query.call_count, 4)

    def test_ibus_uses_its_own_private_engine_only(self):
        address = "unix:path=/tmp/qa/test-ibus"
        self.run.side_effect = ["xkb:us::eng", "", "xkb:us::eng", "", "libpinyin", "", "xkb:us::eng"]
        with patch.dict(os.environ, {"TAOMNI_QA_BROWSER_IME": "ibus", "XDG_RUNTIME_DIR": "/tmp/qa",
                                     "IBUS_ADDRESS": address}):
            self.backend.ime(None, self.send)
        self.query.assert_not_called()
        read = call("ibus", "engine")
        select = ("gdbus", "call", "--address", address, "--dest", "org.freedesktop.IBus",
                  "--object-path", "/org/freedesktop/IBus", "--method", "org.freedesktop.IBus.SetGlobalEngine")
        self.assertEqual(self.run.call_args_list, [
            read, call(*select, "xkb:us::eng"), read, call(*select, "libpinyin"),
            read, call(*select, "xkb:us::eng"), read])
        self.assertEqual(self.send.call_args_list, [call(key) for key in "xnihao "])

    def test_ibus_rejects_another_runtime_or_non_posix_address_before_input(self):
        for address in ("unix:path=/tmp/other/test-ibus", r"unix:path=\tmp\qa\test-ibus"):
            with self.subTest(address=address), patch.dict(os.environ, {
                    "TAOMNI_QA_BROWSER_IME": "ibus", "XDG_RUNTIME_DIR": "/tmp/qa", "IBUS_ADDRESS": address}):
                with self.assertRaisesRegex(StepError, "Unexpected input bus"):
                    self.backend.ime(None, self.send)
                self.run.assert_not_called()
                self.send.assert_not_called()
