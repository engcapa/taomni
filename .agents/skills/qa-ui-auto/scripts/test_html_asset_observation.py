import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from PIL import Image, ImageDraw

from qa_ui_auto.html_asset_observation import CASE, COLORS, asset_files, fresh_frame, matching_pixels, observe
from qa_ui_auto.native_steps import NativeStepContext
from qa_ui_auto.steps import StepError


class HtmlAssetObservationTests(unittest.TestCase):
    def test_native_context_observes_both_webview_snapshots_without_browser_flags(self):
        with TemporaryDirectory() as temp:
            folder = Path(temp) / CASE
            folder.mkdir()
            manifest = {"schema": "qa.file-open-fixture.v1", "mode": "native",
                        "files": {k: hashlib.sha256(v).hexdigest() for k, v in asset_files().items()}}
            (folder / "file-open-fixture.json").write_text(json.dumps(manifest), encoding="utf8")
            session = Mock()
            session.execute.return_value = {"width": 192, "height": 64, "centers": [[32, 32], [96, 32], [160, 32]],
                                            "owner": "a", "generation": 1, "detached": False}
            image = Image.new("RGB", (192, 64))
            for index, color in enumerate(COLORS):
                image.paste(color, (index * 64, 0, (index + 1) * 64, 64))
            session.screenshot.side_effect = lambda target: image.save(target)
            ctx = NativeStepContext(session, folder, {})
            for phase in ("open", "return"):
                self.assertIn("[121, 121, 121]", observe(ctx, phase, "native"))
                receipt = json.loads((folder / f"html-assets-{phase}.json").read_text("utf8"))
                self.assertTrue(receipt["passed"])
                self.assertEqual(receipt["phase"], phase)
                with self.assertRaisesRegex(StepError, "reused"):
                    observe(ctx, phase, "native")
            self.assertEqual(session.screenshot.call_count, 2)
            self.assertEqual(session.execute.call_count, 4)

    def test_scaled_center_patches_require_three_separate_resources(self):
        image = Image.new("RGB", (800, 600), "white")
        geometry = {"width": 400, "height": 300, "centers": [(32, 32), (96, 32), (160, 32)]}
        for index, color in enumerate(COLORS):
            ImageDraw.Draw(image).rectangle((index * 128, 0, index * 128 + 127, 127), fill=color)
            self.assertEqual(matching_pixels(image, geometry), [121] * (index + 1) + [0] * (2 - index))
        self.assertEqual(matching_pixels(image, dict(geometry, centers=geometry["centers"][::-1])), [0, 121, 0])
        ImageDraw.Draw(image).line((64, 0, 64, 127), fill="black")
        self.assertLess(matching_pixels(image, geometry)[0], 115)

    def test_empty_hidden_and_out_of_bounds_controls_fail(self):
        for geometry in (None, {}, {"centers": [[0, 0]] * 3}, {"centers": [[11, 1]] * 3, "width": 18, "height": 12}):
            with self.subTest(geometry=geometry), self.assertRaises(StepError):
                matching_pixels(Image.new("RGB", (18, 12)), geometry)

    def test_a_save_must_replace_only_the_original_frame_in_the_original_window(self):
        before = {"owner": "a", "generation": 8, "detached": False}
        for changes in ({}, {"generation": 7}, {"generation": 9, "owner": "b"}, {"generation": 9, "detached": True}):
            self.assertFalse(fresh_frame({**before, **changes}, "after-save", before))
        self.assertTrue(fresh_frame({**before, "generation": 9}, "after-save", before))
        self.assertFalse(fresh_frame(before, "detached", None))

    def test_explorer_reload_and_reopen_require_distinct_generation_transitions(self):
        before = {"owner": "first", "generation": 4, "detached": False}
        refreshed = {**before, "generation": 5}
        reopened = {**refreshed, "owner": "second"}
        for phase, accepted, wrong in (("refreshed", refreshed, reopened), ("reopened", reopened, refreshed)):
            self.assertTrue(fresh_frame(accepted, phase, before))
            for invalid in (before, wrong, {**accepted, "generation": 3}, {**accepted, "detached": True}):
                with self.subTest(phase=phase, invalid=invalid):
                    self.assertFalse(fresh_frame(invalid, phase, before))
        self.assertTrue(fresh_frame(before, "cancelled", before))
        self.assertFalse(fresh_frame(refreshed, "cancelled", before))
        self.assertFalse(fresh_frame(reopened, "cancelled", before))

    def test_only_the_literal_labels_are_allowed(self):
        for args in (None, "other", "../report", {"name": "open"}):
            with self.assertRaises(StepError):
                observe(SimpleNamespace(dry_run=True), args, "browser")
        self.assertEqual(observe(SimpleNamespace(dry_run=True), "open", "browser"), "")
        self.assertEqual(observe(SimpleNamespace(dry_run=True), "return", "native"), "")
