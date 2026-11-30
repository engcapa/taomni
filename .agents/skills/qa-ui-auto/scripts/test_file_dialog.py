import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

from qa_ui_auto import file_dialog, folder_dialog
from qa_ui_auto.steps import StepError


class FileDialogTitles(unittest.TestCase):
    def test_file_picker_resolves_the_webview_title_for_the_runner_platform(self):
        with TemporaryDirectory() as directory:
            ctx = SimpleNamespace(case_dir=Path(directory))
            args = {"kind": "open", "action": "cancel", "title": {"linux": "Select File", "windows": "Open"}}
            with (
                patch.object(file_dialog.platform, "system", return_value="Linux"),
                patch.object(folder_dialog, "linux_dialog", return_value={}) as operate,
            ):
                file_dialog.run(ctx, args)
            operate.assert_called_once_with(ctx, None, title="Select File", kind="open", cancel_after_path=False)
            receipt = json.loads((ctx.case_dir / "native-file-dialogs.jsonl").read_text())
            self.assertEqual(receipt["title"], "Select File")
            for invalid in ({}, {"darwin": "Open"}, {"linux": "   "}, {"windows": 123}):
                with self.subTest(title=invalid), self.assertRaises(StepError):
                    file_dialog.validate(ctx, dict(args, title=invalid))
