import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from qa_ui_auto.media_playback_observation import capture
from qa_ui_auto.steps import StepError


class MediaPlaybackObservationTests(unittest.TestCase):
    def test_retains_passive_decoder_and_source_history(self):
        history = [{"event": "seeked", "mime": "video/mp4", "currentTime": 5, "readyState": 4,
                    "seekable": [[0, 12]], "error": None}]
        with TemporaryDirectory() as directory:
            ctx = SimpleNamespace(case_dir=Path(directory))
            capture(ctx, {"phase": "seeked"}, lambda expression: history)
            self.assertEqual(json.loads((ctx.case_dir / "media-playback-seeked.json").read_text()), history)
            with self.assertRaises(StepError):
                capture(ctx, {"phase": "../source"}, lambda expression: history)
            with self.assertRaises(StepError):
                capture(ctx, {"phase": "seeked"}, lambda expression: [])
