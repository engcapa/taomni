"""Unit tests for Craft OCR, macOS keycode coverage, and PDF page navigation helpers."""
from __future__ import annotations

import io
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import MagicMock, patch

from PIL import Image
import yaml

from qa_ui_auto import craft_canvas_text, export_quality
from qa_ui_auto.steps import StepError


class CraftCanvasTextTests(unittest.TestCase):
    def test_word_canvas_regions_cover_their_controls_without_adjacent_content(self):
        root = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests" / "cases"

        def observation(case, name):
            source = next(root.glob(f"TC-TAOFFICE-{case}-*.testcase.yaml"))
            steps = yaml.safe_load(source.read_text(encoding="utf-8"))["steps"]
            return next(step["assert_craft_canvas_text"] for step in steps
                        if step.get("assert_craft_canvas_text", {}).get("name") == name)

        # In the 1230 x 734 CSS-pixel frame at 70%, the body box spans
        # (467, 519) to (659, 569) between the table and the separate note.
        body = observation("071", "word-reopened-body-textbox")
        self.assertEqual(body["contains"], "正文合同备注")
        box = body["relative_region"]
        self.assertTrue(399 < box["y"] * 734 <= 519)
        self.assertTrue(569 <= (box["y"] + box["height"]) * 734 < 603)
        self.assertLessEqual(box["x"] * 1230, 467)
        self.assertGreaterEqual((box["x"] + box["width"]) * 1230, 659)

        # The compact Windows Views button sits higher than the expanded
        # Linux group's caption. Neither the menu row nor document may match.
        editing = observation("125", "word-editing-mode")
        self.assertEqual(editing["pattern"], "Print Layout|Views")
        ribbon = editing["region"]
        self.assertTrue(68 <= ribbon["y"] <= 110)
        self.assertTrue(153 <= ribbon["y"] + ribbon["height"] <= 160)
        self.assertLessEqual(ribbon["x"], 15)
        self.assertGreaterEqual(ribbon["x"] + ribbon["width"], 140)

    def test_bordered_field_retries_preserve_the_exact_label_and_click_location(self):
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(case_dir=Path(tmp), dry_run=False)
            ctx.session.execute.return_value = dict(left=70, top=80, right=730, bottom=560,
                                                    width=800, height=600)
            ctx.session.screenshot.side_effect = Image.new("RGB", (1600, 1200), "white").save
            args = dict(name="comment", contains="Add a comment",
                        region=dict(x=-270, y=224, width=186, height=102))
            header = "level\tblock_num\tpar_num\tline_num\tleft\ttop\twidth\theight\ttext\n"
            # At 2x device scale and 5x OCR scale, (516, 366) includes 16 px
            # of padding and maps to (50, 35) within the right-anchored crop.
            words = ("5\t1\t1\t1\t396\t356\t60\t20\tAdd\n"
                     "5\t1\t1\t1\t465\t356\t20\t20\ta\n"
                     "5\t1\t1\t1\t496\t356\t140\t20\tcomment\n")
            wrong = header + words.replace("comment", "comments")
            duplicate = header + words + words.replace("356", "410").replace("5\t1\t", "5\t2\t")
            with (patch.object(craft_canvas_text.time, "sleep"),
                  patch.object(craft_canvas_text.subprocess, "check_output",
                               side_effect=[wrong, wrong, wrong, header + words]),
                  patch("qa_ui_auto.craft_canvas_input.point") as click):
                craft_canvas_text.click(ctx, args)
                self.assertEqual(ctx.session.screenshot.call_count, 2)
                click.assert_called_once_with(ctx, {"x": 440, "y": 259})
            with Image.open(ctx.case_dir / "comment.crop.png") as crop:
                self.assertEqual(crop.size, (186 * 2 * 5 + 32, 102 * 2 * 5 + 32))
            ctx.session.screenshot.reset_mock()
            with (patch.object(craft_canvas_text.time, "sleep"),
                  patch.object(craft_canvas_text.subprocess, "check_output", return_value=duplicate),
                  patch("qa_ui_auto.craft_canvas_input.point") as click):
                with self.assertRaises(StepError):
                    craft_canvas_text.click(ctx, args)
                self.assertEqual(ctx.session.screenshot.call_count, 3)
                click.assert_not_called()

    def test_footer_spacing_preserves_glyph_columns_and_only_widens_gaps(self):
        sample = Image.new("L", (6, 3), 255)
        sample.putpixel((1, 1), 0)
        sample.putpixel((2, 1), 133)
        sample.putpixel((4, 1), 51)
        line = craft_canvas_text._space_footer(sample)
        self.assertEqual(line.size, (5, 1))
        self.assertEqual(line.tobytes(), bytes([0, 133, 255, 255, 51]))

    def test_chinese_field_uses_binary_crop_without_accepting_a_wrong_value(self):
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(dry_run=False, case_dir=Path(tmp))
            ctx.session.execute.return_value = dict(left=0, top=0, right=80, bottom=50,
                                                    width=80, height=50)
            shot = Image.linear_gradient("L").resize((80, 50))
            ctx.session.screenshot.side_effect = shot.save
            args = dict(name="field", contains="键盘", language="chi_sim",
                        relative_region=dict(x=0, y=0, width=1, height=1))
            with patch.object(craft_canvas_text.subprocess, "check_output",
                              side_effect=["[人", "馆和", "键盘"]):
                craft_canvas_text.verify(ctx, args)
            with Image.open(ctx.case_dir / "field.binary.png") as crop:
                self.assertEqual(set(crop.tobytes()), {0, 255})
            self.assertEqual((ctx.case_dir / "field.txt").read_text(encoding="utf-8"), "键盘")
            with patch.object(craft_canvas_text.subprocess, "check_output", return_value="键报"), \
                    patch.object(craft_canvas_text.time, "sleep"):
                with self.assertRaises(StepError):
                    craft_canvas_text.verify(ctx, args)

    def test_small_footer_keeps_the_exact_text_expectation(self):
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(dry_run=False, case_dir=Path(tmp))
            ctx.session.execute.return_value = dict(left=0, top=0, right=320, bottom=40,
                                                    width=320, height=40)
            ctx.session.screenshot.side_effect = Image.new("L", (320, 40)).save
            args = dict(name="footer", contains="Section page v of 6",
                        relative_region=dict(x=0, y=0, width=1, height=1))
            with patch.object(craft_canvas_text.subprocess, "check_output",
                              side_effect=["", "", "Section page v of 6"]):
                craft_canvas_text.verify(ctx, args)
            with Image.open(ctx.case_dir / "footer.tall.png") as crop:
                self.assertEqual(crop.size, (2112, 432))
            with (patch.object(craft_canvas_text.subprocess, "check_output", return_value="Section page w of 6"),
                  patch.object(craft_canvas_text.time, "sleep"),
                  self.assertRaises(StepError)):
                craft_canvas_text.verify(ctx, args)

    def test_relative_region_tracks_frame_and_rejects_out_of_bounds(self):
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(dry_run=False, case_dir=Path(tmp))
            ctx.session.execute.return_value = dict(left=20, top=40, right=420, bottom=240,
                                                    width=480, height=260)
            ctx.session.screenshot.side_effect = lambda path: Image.new("RGB", (960, 520)).save(path)
            region = dict(x=0.25, y=0.5, width=0.5, height=0.25)
            args = dict(name="selected", contains="Status", relative_region=region)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value="Status"):
                craft_canvas_text.verify(ctx, args)
            with Image.open(ctx.case_dir / "selected.crop.png") as crop:
                self.assertEqual(crop.size, (1632, 432))
            for change in (dict(width=0), dict(y=0.9), dict(x=-0.1), dict(height=True)):
                with self.assertRaises(StepError):
                    craft_canvas_text.verify(ctx, dict(args, relative_region={**region, **change}))

    def test_text_center_rejects_plain_text_without_level_header(self) -> None:
        with self.assertRaises(StepError):
            craft_canvas_text.text_center("File\nHome\nSlide Show\n", "Slide Show")

    def test_grid_edges_do_not_hide_or_merge_cell_labels(self):
        header = "level\tblock_num\tpar_num\tline_num\tleft\ttop\twidth\theight\ttext\n"
        row = "5\t81\t1\t1\t123\t867\t166\t38\t"
        for label in ("|Monitor", "Monitor|", "|Monitor|"):
            self.assertEqual(craft_canvas_text.text_center(header + row + label, "Monitor"), (206, 886))
        self.assertIsNone(craft_canvas_text.text_center(header + row + "Mon|itor", "Monitor"))
        self.assertIsNone(craft_canvas_text.text_center(header + row + "|Monitors", "Monitor"))
        duplicate = header + row + "|Monitor\n" + row + "Monitor"
        self.assertIsNone(craft_canvas_text.text_center(duplicate, "Monitor"))

    def test_text_center_parses_tsv_and_finds_unique_phrase(self) -> None:
        tsv = "\n".join([
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
            "5\t1\t1\t1\t1\t1\t100\t40\t60\t20\t95\tSlide",
            "5\t1\t1\t1\t1\t2\t170\t40\t70\t20\t95\tShow",
        ])
        self.assertEqual(craft_canvas_text.text_center(tsv, "Slide Show"), (170.0, 50.0))

    def test_text_center_joins_split_cjk_tokens_with_ocr_quotes(self) -> None:
        tsv = "\n".join([
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
            "5\t1\t1\t1\t1\t1\t40\t80\t16\t18\t92\t“关",
            "5\t1\t1\t1\t1\t2\t58\t80\t16\t18\t92\t闭",
            "5\t1\t1\t1\t1\t3\t76\t80\t16\t18\t92\t母",
            "5\t1\t1\t1\t1\t4\t94\t80\t16\t18\t92\t版",
            "5\t1\t1\t1\t1\t5\t112\t80\t16\t18\t92\t视",
            "5\t1\t1\t1\t1\t6\t130\t80\t16\t18\t92\t图”",
        ])
        self.assertEqual(craft_canvas_text.text_center(tsv, "关闭母版视图"), (93.0, 89.0))

    def test_click_uses_explicit_tsv_config_flags_and_maps_padded_region_coords(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 100.0, "top": 50.0, "right": 900.0, "bottom": 650.0,
                "width": 1000.0, "height": 700.0,
            }

            def save_shot(path: Path) -> None:
                Image.new("RGB", (2000, 1400), color=(240, 240, 240)).save(path)

            ctx.session.screenshot.side_effect = save_shot
            # Region: x=10, y=20, width=100, height=30 -> sx=2, sy=2, scale=4, pad=16
            # Click at crop center: (16 + 400, 16 + 120) -> frame relative x=10+50=60, y=20+15=35
            tsv = "\n".join([
                "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
                "5\t1\t1\t1\t1\t1\t396\t126\t40\t20\t95\t100%",
            ])
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value=tsv) as run_ocr, \
                 patch("qa_ui_auto.craft_canvas_input.point") as click_point:
                result = craft_canvas_text.click(ctx, {
                    "name": "word-view-100",
                    "contains": "100%",
                    "region": {"x": 10, "y": 20, "width": 100, "height": 30},
                })
                click_point.assert_called_once_with(ctx, {"x": 60, "y": 35})
                click_point.reset_mock()
                craft_canvas_text.click(ctx, {
                    "name": "word-view-relative",
                    "contains": "100%",
                    "relative_region": {"x": 10 / 800, "y": 20 / 600, "width": 100 / 800, "height": 30 / 600},
                })
            self.assertIn("100%", result)
            cmd = run_ocr.call_args.args[0]
            self.assertNotIn("tsv", cmd)
            self.assertIn("-c", cmd)
            self.assertIn("tessedit_create_tsv=1", cmd)
            self.assertIn("tessedit_create_txt=0", cmd)
            click_point.assert_called_once_with(ctx, {"x": 60, "y": 35})

    def test_click_retries_with_automatic_segmentation_for_tinted_form_fields(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0.0, "top": 0.0, "right": 800.0, "bottom": 600.0,
                "width": 800.0, "height": 600.0,
            }
            ctx.session.screenshot.side_effect = lambda p: Image.new("RGB", (800, 600), color=(213, 226, 245)).save(p)
            empty_tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n"
            hit_tsv = empty_tsv + "5\t1\t1\t1\t1\t1\t400\t200\t80\t20\t95\tRowan\n"
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", side_effect=[empty_tsv, empty_tsv, empty_tsv, hit_tsv]) as run_ocr, \
                 patch("qa_ui_auto.craft_canvas_input.point") as click_point:
                result = craft_canvas_text.click(ctx, {"name": "original-contact", "contains": "Rowan"})
            self.assertIn("Rowan", result)
            self.assertEqual(run_ocr.call_count, 4)
            self.assertTrue(run_ocr.call_args.args[0][1].endswith(".ink.png"))
            self.assertEqual(run_ocr.call_args.args[0][6], "3")
            click_point.assert_called_once_with(ctx, {"x": 220, "y": 105})

    def test_click_supports_double_action_and_occurrence_selection(self) -> None:
        tsv = "\n".join([
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
            "5\t1\t1\t1\t1\t1\t100\t40\t60\t20\t95\tReplace",
            "5\t1\t2\t1\t1\t1\t120\t220\t60\t20\t95\tReplace",
            "5\t1\t2\t1\t1\t2\t190\t220\t30\t20\t95\tAll",
            "5\t1\t2\t1\t1\t3\t260\t220\t60\t20\t95\tReplace",
        ])
        self.assertIsNone(craft_canvas_text.text_center(tsv, "Replace"))
        self.assertEqual(craft_canvas_text.text_center(tsv, "Replace", occurrence="first"), (130.0, 50.0))
        self.assertEqual(craft_canvas_text.text_center(tsv, "Replace", occurrence="last"), (290.0, 230.0))

        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0.0, "top": 0.0, "right": 800.0, "bottom": 600.0,
                "width": 800.0, "height": 600.0,
            }
            ctx.session.screenshot.side_effect = lambda p: Image.new("RGB", (800, 600), color="white").save(p)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value=tsv), \
                 patch("qa_ui_auto.craft_canvas_input.point") as click_point:
                craft_canvas_text.click(ctx, {
                    "name": "replace-btn",
                    "contains": "Replace",
                    "occurrence": "last",
                    "action": "double",
                })
            click_point.assert_called_once_with(ctx, {"x": 145, "y": 115, "action": "double"})

    def test_click_applies_optional_pixel_offset_to_located_text(self) -> None:
        tsv = "\n".join([
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
            "5\t1\t1\t1\t1\t1\t200\t100\t80\t20\t95\tLines",
        ])
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(case_dir=Path(tmp), dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0.0, "top": 0.0, "right": 800.0, "bottom": 600.0,
                "width": 800.0, "height": 600.0,
            }
            ctx.session.screenshot.side_effect = lambda p: Image.new("RGB", (800, 600), color="white").save(p)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value=tsv), \
                 patch("qa_ui_auto.craft_canvas_input.point") as click_point:
                craft_canvas_text.click(ctx, {
                    "name": "ppt-shapes-lines",
                    "contains": "Lines",
                    "offset": {"dx": 22, "dy": 24},
                })
            click_point.assert_called_once_with(ctx, {"x": 142, "y": 79})
            with self.assertRaises(StepError):
                craft_canvas_text.click(ctx, {
                    "name": "bad-offset",
                    "contains": "Lines",
                    "offset": {"dx": "22", "dy": 24},
                })

    def test_reopened_form_reads_tinted_field_value_with_secondary_ocr(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            case_dir = Path(directory)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0, "top": 0, "right": 800, "bottom": 600,
                "width": 800, "height": 600,
            }
            ctx.session.screenshot.side_effect = lambda path: Image.new("RGB", (800, 600), (213, 226, 245)).save(path)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", side_effect=["Contact\n"] * 3 + ["Protected contact\n"]) as ocr, \
                 patch("qa_ui_auto.craft_canvas_input.point") as pointer:
                result = craft_canvas_text.verify(ctx, {"name": "reopened-form", "contains": "Protected contact"})
            self.assertIn("Protected contact", result)
            self.assertEqual(ocr.call_count, 4)
            self.assertTrue(ocr.call_args.args[0][1].endswith(".ink.png"))
            self.assertEqual((case_dir / "reopened-form.txt").read_text(encoding="utf-8"), "Protected contact\n")
            pointer.assert_not_called()

    def test_verify_supports_regex_pattern_with_backreference(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0.0, "top": 0.0, "right": 800.0, "bottom": 600.0,
                "width": 800.0, "height": 600.0,
            }
            ctx.session.screenshot.side_effect = lambda p: Image.new("RGB", (800, 600), color="white").save(p)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value="Page 5 of 5 1259 words\n"):
                result = craft_canvas_text.verify(ctx, {
                    "name": "word-contract-final-page",
                    "pattern": r"Page ([4-9]) of \1",
                    "region": {"x": 0, "y": -28, "width": 135, "height": 28},
                })
            self.assertIn("Page 5 of 5", result)

            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", return_value="Page 1 of 5 1259 words\n"), \
                 patch("qa_ui_auto.craft_canvas_text.time.sleep"):
                with self.assertRaises(StepError):
                    craft_canvas_text.verify(ctx, {
                        "name": "word-contract-mismatch",
                        "pattern": r"Page ([4-9]) of \1",
                        "region": {"x": 0, "y": -28, "width": 135, "height": 28},
                    })

    def test_relative_assertion_retries_tinted_form_value_with_automatic_segmentation(self):
        with tempfile.TemporaryDirectory() as tmp:
            ctx = MagicMock(case_dir=Path(tmp), dry_run=False)
            ctx.session.execute.return_value = dict(
                left=0, top=0, right=800, bottom=600, width=800, height=600,
            )
            ctx.session.screenshot.side_effect = lambda path: Image.new("RGB", (800, 600)).save(path)
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output",
                       side_effect=["Contact", "Contact", "Contact\nFirst revision"]) as ocr:
                craft_canvas_text.verify(ctx, {
                    "name": "contact", "contains": "First revision",
                    "relative_region": dict(x=0.28, y=0.20, width=0.45, height=0.32),
                })
            self.assertEqual(ocr.call_args.args[0][6], "3")
            ctx.session.screenshot.assert_called_once()

    def test_click_region_retries_with_automatic_segmentation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            ctx = MagicMock(case_dir=case_dir, dry_run=False)
            ctx.session.execute.return_value = {
                "left": 0.0, "top": 0.0, "right": 800.0, "bottom": 600.0,
                "width": 800.0, "height": 600.0,
            }
            ctx.session.screenshot.side_effect = lambda p: Image.new("RGB", (800, 600), color="white").save(p)
            empty_tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n"
            hit_tsv = empty_tsv + "5\t1\t1\t1\t1\t1\t200\t120\t80\t24\t95\t审阅\n"
            with patch("qa_ui_auto.craft_canvas_text.subprocess.check_output", side_effect=[empty_tsv, empty_tsv, hit_tsv]) as run_ocr, \
                 patch("qa_ui_auto.craft_canvas_input.point") as click_point:
                result = craft_canvas_text.click(ctx, {
                    "name": "deckcraft-zh-review-tab",
                    "contains": "审阅",
                    "language": "chi_sim",
                    "region": {"x": 0, "y": 24, "width": 130, "height": 390},
                })
            self.assertIn("审阅", result)
            self.assertEqual(run_ocr.call_count, 3)
            self.assertEqual(run_ocr.call_args.args[0][6], "3")
            click_point.assert_called_once()

    def test_craft_menu_input_prefers_active_visible_workspace_iframe(self) -> None:
        from qa_ui_auto import craft_menu_input

        session = MagicMock()
        session.execute.side_effect = [True, False, True, False, False]
        explorer = '[data-testid="explorer-platform-view"] [data-testid="file-viewer"][data-active="true"] '
        self.assertEqual(craft_menu_input._visible_selector(session), explorer + craft_menu_input.SELECTOR)
        self.assertEqual(craft_menu_input._visible_selector(session), craft_menu_input.ACTIVE_SELECTOR)
        self.assertEqual(craft_menu_input._visible_selector(session), craft_menu_input.SELECTOR)


class MacosKeycodeCoverageTests(unittest.TestCase):
    def test_all_yaml_craft_canvas_keys_are_supported_on_macos(self) -> None:
        root = Path(__file__).resolve().parents[4]
        script = (Path(__file__).resolve().parent / "qa_ui_auto" / "html_preview_macos.js").read_text(encoding="utf-8")
        match = re.search(r"const codes\s*=\s*\{([^}]+)\}", script)
        self.assertIsNotNone(match, "Expected codes table in html_preview_macos.js")
        supported = set(re.findall(r'"([^"]+)"\s*:\s*\d+', match.group(1))) | set(
            re.findall(r'([A-Za-z0-9\[\]]+)\s*:\s*\d+', match.group(1))
        )
        self.assertTrue({"Space", "Backspace", "Delete", "PageUp", "PageDown", "F10", "Home", "End"} <= supported)

        for case_file in sorted((root / "qa-ui-auto-tests" / "cases").glob("*.testcase.yaml")):
            data = yaml.safe_load(case_file.read_text(encoding="utf-8"))
            for step in data.get("steps", []):
                if "craft_canvas_keys" not in step:
                    continue
                args = step["craft_canvas_keys"]
                chords = args.get("macos_keys", args.get("keys", []))
                for chord in chords:
                    key = chord.split("+")[-1]
                    # The bridge sends every single-character key via keystroke;
                    # longer names must be present in the explicit codes table.
                    if not re.fullmatch(r"[A-Za-z0-9]", key) and len(key) > 1:
                        self.assertIn(key, supported, f"{case_file.name} uses unsupported macOS key {key!r}")


class BrowserExportQualityTests(unittest.TestCase):
    def test_browser_reads_vfs_bytes_and_runs_inspect_quality(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            case_dir = Path(tmp)
            (case_dir / "file-open-fixture.json").write_text(
                '{"mode": "browser", "root": "/qa/root", "files": {"report.pdf": "abc"}}',
                encoding="utf-8",
            )
            ctx = MagicMock(case_dir=case_dir, step_index=46, dry_run=False)
            ctx.page.evaluate.return_value = list(b"%PDF-1.4\n")
            with patch("qa_ui_auto.export_quality.inspect_quality", return_value={"pages": ["a", "b", ""]}) as inspect:
                export_quality.browser(ctx, {"path": "/qa/root/report.pdf", "kind": "pdfcraft-inserted-page"})
            inspect.assert_called_once()
            saved = case_dir / "vfs-46-report.pdf"
            self.assertEqual(saved.read_bytes(), b"%PDF-1.4\n")
            self.assertTrue((case_dir / "pdfcraft-inserted-page-quality.json").exists())


if __name__ == "__main__":
    unittest.main()
