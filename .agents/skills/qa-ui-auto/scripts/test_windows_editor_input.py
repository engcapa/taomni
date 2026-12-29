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
from qa_ui_auto.steps import StepError


class WindowsEditorInput(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.ctx = SimpleNamespace(
            case_dir=Path(root.name), dry_run=False,
            session=SimpleNamespace(application="taomni.exe", execute=lambda _: True),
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
        filename = {"v": "native-paste", "c": "native-copy", "a": "native-select-all"}[key]
        lines = (self.ctx.case_dir / f"{filename}.jsonl").read_text("utf-8").splitlines()
        record = json.loads(lines[-1])
        self.assertEqual(record["passed"], accepted)
        self.assertIs(record["syntheticClipboardEvent"], False)
        if accepted:
            self.assertEqual(record["osInputsAccepted"], 4)

    def test_windows_requires_exact_acknowledgement_and_never_repeats_a_failed_chord(self):
        base = {"pid": 43, "window": 51, "transport": "Windows OS Ctrl+V"}
        for extra in [{}, {"osInputsAccepted": 3}, {"osInputsAccepted": 4, "pid": 0},
                      {"osInputsAccepted": "4"}, {"osInputsAccepted": 4, "window": False},
                      {"osInputsAccepted": 4, "transport": "Windows OS Ctrl+X"}]:
            with self.subTest(extra=extra):
                self.deliver(native_paste.run, "v", {**base, **extra}, False)

    def test_windows_accepts_each_supported_edit_action_once(self):
        for key, action in [("v", native_paste.run), ("c", native_paste.copy), ("a", native_paste.select_all)]:
            self.deliver(action, key, {
                "pid": 7, "window": 28, "transport": f"Windows OS Ctrl+{key.upper()}",
                "osInputsAccepted": 4,
            }, True)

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
