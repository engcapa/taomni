import unittest
from pathlib import Path
from unittest.mock import MagicMock

from qa_ui_auto.steps import StepContext, StepError
from qa_ui_auto.steps.wordcraft import (
    _matches_run,
    click_wordcraft_page,
    wordcraft_layout,
    wordcraft_paragraph,
    wordcraft_state,
    wordcraft_view,
)


def _ctx(dry_run: bool = False, evaluate_result=None):
    canvas = MagicMock()
    canvas.evaluate.return_value = evaluate_result
    frame = MagicMock()
    frame.locator.return_value.first = canvas
    page = MagicMock()
    page.frame_locator.return_value = frame
    ctx = StepContext(page=page, case_id="TC-TEST", case_dir=Path("."), cfg={}, env={}, dry_run=dry_run)
    return ctx, canvas


class WordCraftStepsTest(unittest.TestCase):
    def test_matches_run_normalizes_color_underline_and_absent_props(self):
        runs = [
            {"start": 0, "end": 5, "props": {"bold": True, "italic": True, "underline": "single", "strike": True, "size": 18.0, "color": {"Rgb": [217, 54, 62]}}},
            {"start": 5, "end": 18, "props": {"italic": True}},
        ]
        self.assertTrue(_matches_run(runs, {"start": 0, "end": 5, "bold": True, "italic": True, "underline": True, "strike": True, "size": 18, "color": "#D9363E"}))
        self.assertTrue(_matches_run(runs, {"start": 5, "end": 18, "bold": False, "italic": True, "strike": False}))
        self.assertFalse(_matches_run(runs, {"start": 0, "end": 5, "bold": False}))
        self.assertFalse(_matches_run(runs, {"start": 2, "end": 10, "bold": False}))
        self.assertTrue(_matches_run(runs, {"start": 2, "end": 10, "italic": True}))
        self.assertTrue(_matches_run([], {"start": 0, "end": 5, "bold": False, "italic": False}))

    def test_view_validation_and_review_tab(self):
        ctx, _ = _ctx(dry_run=True)
        wordcraft_view(ctx, "review-tab")
        with self.assertRaises(StepError):
            wordcraft_view(ctx, "invalid-view")

    def test_paragraph_validation_and_run_check(self):
        ctx, _ = _ctx(evaluate_result={
            "text": "Owner approval is required.",
            "style": "Normal",
            "align": "center",
            "left_indent_pt": 0,
            "line_multiple": None,
            "runs": [{"start": 0, "end": 5, "props": {"bold": True, "italic": True}}],
        })
        wordcraft_paragraph(ctx, {"index": 2, "style": "Normal", "align": "center", "run": {"start": 0, "end": 5, "bold": True, "italic": True}})
        with self.assertRaises(StepError):
            wordcraft_paragraph(ctx, {"index": 2})

    def test_layout_blank_pages_and_numbers(self):
        ctx, _ = _ctx(evaluate_result={
            "page_count": 6,
            "paper_pt": [[504, 576], [504, 576], [576, 504], [576, 504], [576, 504], [504, 576]],
            "caret_page": 3,
            "zoom": 0.9,
            "blank_pages": [2, 5],
            "page_numbers": [5, 6, 9, 10, 11, 8],
        })
        wordcraft_layout(ctx, {"page_count": 6, "blank_pages": [2, 5], "page_numbers": [5, 6, 9, 10, 11, 8], "zoom": 0.9})

    def test_state_checks_story_comments_revisions_and_parts(self):
        ctx, _ = _ctx(evaluate_result={
            "story_kind": "textBox",
            "selection_text": "Owner",
            "dialog": None,
            "track_changes": True,
            "part_texts": ["Operations planning", "正文文本框已更新", "Separate textbox note"],
            "table_cells": [["Task", "Status"], ["Pilot", "Ready"]],
            "dirty": True,
            "comments": ["复核条款"],
            "revisions": [" approved"],
        })
        wordcraft_state(ctx, {
            "story_kind": "textBox",
            "selection_text": "Owner",
            "dialog": None,
            "comments_count": 1,
            "comment_texts": ["复核条款"],
            "comment_absent": ["deleted"],
            "track_changes": True,
            "revisions_count": 1,
            "revision_texts": ["approved"],
            "part_texts": ["正文文本框已更新", "Separate textbox note"],
            "table_cells": [["Task", "Status"], ["Pilot", "Ready"]],
            "dirty": True,
        })

    def test_click_wordcraft_page_supports_click_and_double(self):
        ctx, canvas = _ctx(evaluate_result={"x": 240.0, "y": 360.0})
        click_wordcraft_page(ctx, {"page": 1, "x_pt": 246, "y_pt": 366})
        canvas.click.assert_called_once_with(position={"x": 240.0, "y": 360.0})
        click_wordcraft_page(ctx, {"page": 1, "x_pt": 403, "y_pt": 40, "action": "double"})
        canvas.dblclick.assert_called_once_with(position={"x": 240.0, "y": 360.0})
        click_wordcraft_page(ctx, {"balloon": 0})
        self.assertEqual(canvas.click.call_count, 2)
        with self.assertRaises(StepError):
            click_wordcraft_page(ctx, {"page": 0, "x_pt": 10, "y_pt": 10})
        with self.assertRaises(StepError):
            click_wordcraft_page(ctx, {"balloon": -1})


if __name__ == "__main__":
    unittest.main()
