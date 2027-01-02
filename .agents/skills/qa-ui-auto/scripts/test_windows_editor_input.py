"""Require a complete, owned Win32 Ctrl chord before recording delivery."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto import native_paste
from qa_ui_auto.craft_menu_input import SELECTOR as CRAFT
from qa_ui_auto.steps import StepError


class WindowsEditorInput(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.ctx = SimpleNamespace(
            case_dir=Path(root.name), dry_run=False,
            session=SimpleNamespace(application="taomni.exe", execute=lambda _: True,
                                    request=lambda *_: {"title": "QA fixture", "width": 800, "height": 600},
                                    endpoint=lambda path: path),
        )
        self.args = {"selector": ".cm-content"}

    def deliver(self, action, key, wire, accepted):
        result = subprocess.CompletedProcess([], 0, stdout=json.dumps(wire), stderr="")
        with patch.object(native_paste.platform, "system", return_value="Windows"), \
                patch.object(native_paste.subprocess, "run", return_value=result) as run:
            if accepted:
                self.assertIn(f"Windows OS Ctrl+{key.upper()}", action(self.ctx, self.args))
            else:
                with self.assertRaisesRegex(StepError, "incomplete Windows"):
                    action(self.ctx, self.args)
            run.assert_called_once()
            self.assertEqual(run.call_args.kwargs["env"]["QA_EDIT_KEY"], key)
            self.assertEqual(run.call_args.kwargs["creationflags"], 0x08000000)
            self.assertEqual(run.call_args.kwargs["env"]["QA_EDIT_TITLE"], "QA fixture")
        filename = {"v": "native-paste", "c": "native-copy", "a": "native-select-all"}[key]
        lines = (self.ctx.case_dir / f"{filename}.jsonl").read_text("utf-8").splitlines()
        record = json.loads(lines[-1])
        self.assertEqual(record["passed"], accepted)
        self.assertIs(record["syntheticClipboardEvent"], False)
        if accepted:
            self.assertEqual(record["osInputsAccepted"], 4)
            self.assertIs(record["trustedKeydown"], True)
            self.assertNotEqual(record["focusedChild"], record["window"])

    def test_windows_requires_exact_acknowledgement_and_never_repeats_a_failed_chord(self):
        base = {"pid": 43, "window": 51, "transport": "Windows OS Ctrl+V", "focusedChild": 53}
        for extra in [{}, {"osInputsAccepted": 3}, {"osInputsAccepted": 4, "pid": 0},
                      {"osInputsAccepted": "4"}, {"osInputsAccepted": 4, "window": False},
                      {"osInputsAccepted": 4, "transport": "Windows OS Ctrl+X"},
                      {"osInputsAccepted": 4, "focusedChild": 51},
                      {"osInputsAccepted": 4, "focusedChild": False},
                      {"osInputsAccepted": 4, "focusedChild": -1}]:
            with self.subTest(extra=extra):
                self.deliver(native_paste.run, "v", {**base, **extra}, False)

    def test_windows_accepts_each_supported_edit_action_once(self):
        for key, action in [("v", native_paste.run), ("c", native_paste.copy), ("a", native_paste.select_all)]:
            self.deliver(action, key, {
                "pid": 7, "window": 28, "transport": f"Windows OS Ctrl+{key.upper()}",
                "osInputsAccepted": 4, "focusedChild": 32,
            }, True)

    def test_windows_rejects_os_receipt_without_a_trusted_key_in_the_original_editor(self):
        receipt = {"pid": 7, "window": 28, "transport": "Windows OS Ctrl+V",
                   "osInputsAccepted": 4, "focusedChild": 32}
        result = subprocess.CompletedProcess([], 0, stdout=json.dumps(receipt), stderr="")
        calls = []

        def read(script):
            calls.append(script)
            return False if "received()" in script else True

        self.ctx.session.execute = read
        with patch.object(native_paste.platform, "system", return_value="Windows"), \
                patch.object(native_paste.subprocess, "run", return_value=result) as run:
            with self.assertRaisesRegex(StepError, "trusted.*editor"):
                native_paste.run(self.ctx, self.args)
            run.assert_called_once()
        self.assertTrue(any("isTrusted" in script for script in calls))
        self.assertTrue(any("dispose()" in script for script in calls))
        self.assertNotIn("dispatchEvent", "".join(calls))
        self.assertNotIn("ClipboardEvent", "".join(calls))
        record = json.loads((self.ctx.case_dir / "native-paste.jsonl").read_text("utf-8"))
        self.assertFalse(record["passed"])
        self.assertFalse(record["trustedKeydown"])

    def test_windows_confirms_craft_only_in_original_focused_frame_and_always_exits(self):
        ref = {"element-6066-11e4-a52e-4f735466cecf": "focused-second-editor"}
        src = "http://tauri.localhost/__taomni_plugins__/taoffice-pdf/0.3.47/frontend/craft-editor.sandbox.html#workspace"
        receipt = {"pid": 7, "window": 28, "transport": "Windows OS Ctrl+V",
                   "osInputsAccepted": 4, "focusedChild": 32}

        def request(method, path, body):
            if path == "/execute/async":
                return {"title": "QA fixture", "width": 800, "height": 600}
            self.assertEqual((method, path), ("POST", "/frame"))
            transitions.append(body["id"])

        def execute(script):
            if "return {frame" in script:
                self.assertIn("document.activeElement", script)
                self.assertIn('frame.getAttribute("sandbox") !== "allow-scripts"', script)
                return {"frame": ref, "src": src}
            if "isTrusted" in script:
                self.assertEqual(transitions, [ref])
                self.assertIn(src, script)
                self.assertIn('window.origin !== "null"', script)
                self.assertIn("location.href !== frameUrl", script)
                self.assertIn("event.target === element", script)
                self.assertIn("document.hasFocus()", script)
                self.assertNotIn("dispatchEvent", script)
                return focused
            if ".received()" in script:
                self.assertEqual(transitions, [ref])
                return received
            if ".dispose()" in script:
                transitions.append("disposed")
            return True

        def send(*args, **kwargs):
            self.assertEqual(transitions, [ref])
            return subprocess.CompletedProcess([], 0, stdout=json.dumps(receipt))

        self.ctx.session.request = request
        self.ctx.session.execute = execute
        for focused, received in [(True, True), (False, None), (True, None)]:
            with self.subTest(focused=focused, received=received), \
                    patch.object(native_paste.platform, "system", return_value="Windows"), \
                    patch.object(native_paste.subprocess, "run", side_effect=send) as run:
                transitions = []
                if received:
                    native_paste.run(self.ctx, {"selector": CRAFT})
                else:
                    with self.assertRaisesRegex(StepError, "original focus|no trusted"):
                        native_paste.run(self.ctx, {"selector": CRAFT})
                self.assertEqual(run.call_count, int(focused))
                self.assertEqual(transitions, [ref, "disposed", None] if focused else [ref, None])
                lines = (self.ctx.case_dir / "native-paste.jsonl").read_text("utf-8").splitlines()
                record = json.loads(lines[-1])
                self.assertEqual(record["editorContext"], "craft-frame")
                self.assertIs(record["passed"], bool(received))
                if focused:
                    self.assertIs(record["trustedKeydown"], bool(received))
                self.assertNotIn(src, lines[-1])

    def test_windows_never_enters_an_unidentified_or_unexpected_editor_frame(self):
        ref = {"element-6066-11e4-a52e-4f735466cecf": "editor"}
        src = "http://tauri.localhost/__taomni_plugins__/taoffice-word/0.6.55/frontend/craft-editor.sandbox.html"
        for target in [None, {"frame": {}, "src": src}, {"frame": ref, "src": src + "#workspace"},
                       {"frame": ref, "src": src.replace("tauri.localhost", "other.test")},
                       {"frame": ref, "src": src.replace("taoffice-word", "other")},
                       {"frame": ref, "src": src.replace("craft-editor.sandbox", "other")}]:
            with self.subTest(target=target), patch.object(native_paste.platform, "system", return_value="Windows"), \
                    patch.object(native_paste.subprocess, "run") as run, \
                    patch.object(self.ctx.session, "request", wraps=self.ctx.session.request) as request:
                self.ctx.session.execute = lambda script: target if "return {frame" in script else True
                with self.assertRaisesRegex(StepError, "Craft"):
                    native_paste.run(self.ctx, {"selector": CRAFT})
                self.assertEqual([call.args[1] for call in request.call_args_list], ["/execute/async"])
                run.assert_not_called()

    def test_windows_requires_a_unique_owned_webview_and_refuses_shell_only_focus(self):
        script = native_paste.WIN
        self.assertIn("QA_EDIT_TITLE", script)
        self.assertNotIn("process.MainWindowHandle", script)
        self.assertIn("WRY_WEBVIEW", script)
        self.assertIn("Chrome_WidgetWin_1", script)
        self.assertIn("gui.focus==hwnd", script)
        self.assertIn("SetFocus(", script)
        self.assertIn("FocusedChild(hwnd,pid)==", script)
        self.assertIn("finally", script[script.index("SetFocus(child)"):])

    def test_windows_emits_one_checked_batch_and_only_releases_after_partial_delivery(self):
        script = native_paste.WIN
        self.assertIn("GetGUIThreadInfo", script)
        self.assertIn("GetAncestor", script)
        self.assertIn("SendInput(4, chord", script)
        self.assertIn("GetForegroundWindow()!=hwnd", script)
        self.assertNotIn("keybd_event(key,", script)
        partial = script[script.index("if(accepted!=4)"):]
        self.assertIn("KeyUp", partial)
        self.assertNotIn("KeyDown(", partial)
        self.assertNotIn("SendInput(4,", partial)


if __name__ == "__main__":
    unittest.main()
