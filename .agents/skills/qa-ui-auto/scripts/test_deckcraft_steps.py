"""Tests for DeckCraft browser inspection and real canvas interaction steps."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from qa_ui_auto.steps import StepError  # noqa: E402
from qa_ui_auto.steps.deckcraft import (  # noqa: E402
    choose_deckcraft_file,
    click_deckcraft_gallery,
    deckcraft_state,
    drag_deckcraft_slide,
    select_deckcraft_tab,
)


class _FakeCanvas:
    def __init__(self, responses):
        self._responses = list(responses)
        self.calls = []
        self.clicks = []

    def evaluate(self, script, arg=None, timeout=None):
        self.calls.append((script, arg, timeout))
        return self._responses.pop(0)

    def click(self, position=None):
        self.clicks.append(position)


class _FakeCtx:
    def __init__(self, canvas, dry_run=False):
        self.dry_run = dry_run
        frame = SimpleNamespace(locator=lambda _sel: SimpleNamespace(first=canvas))
        self.page = SimpleNamespace(frame_locator=lambda _sel: frame)


class DeckCraftStepsTest(unittest.TestCase):
    def test_state_validation_rejects_unknown_fields(self):
        ctx = _FakeCtx(_FakeCanvas([]), dry_run=True)
        with self.assertRaises(StepError):
            deckcraft_state(ctx, {"bogus": True})
        with self.assertRaises(StepError):
            deckcraft_state(ctx, {"selected_box": {"invalid": 1}})
        with self.assertRaises(StepError):
            deckcraft_state(ctx, {"format": {"unknown": True}})

    def test_state_checks_transition_box_and_format(self):
        canvas = _FakeCanvas([
            {
                "tab": "Transitions",
                "transition": "fade",
                "animations_count": 1,
                "animation_effects": ["appear"],
                "shapes_count": 3,
                "has_connector": True,
                "has_picture": False,
                "selected_shapes": 1,
                "selected_box": {"x": 81.6, "y": 58.8, "w": 842.4, "h": 51.8},
                "showing": False,
                "master_view": False,
                "dialog_open": False,
                "media_count": 0,
                "dirty": True,
                "format": {"bold": True, "italic": True, "underline": True, "align": "center", "bullet": True, "numbering": False},
            }
        ])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.deckcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            deckcraft_state(
                ctx,
                {
                    "transition": "fade",
                    "animations_count": 1,
                    "has_connector": True,
                    "selected_box": {"min_x": 75.0, "min_y": 50.0},
                    "format": {"bold": True, "italic": True, "underline": True, "align": "center", "bullet": True},
                },
            )
        self.assertEqual(canvas.calls[0][1], {"slide": True, "shape": True})

    def test_select_tab_clicks_menu_and_target(self):
        canvas = _FakeCanvas([{"scaleX": 1.0, "scaleY": 1.0, "tab": "Home"}, "Transitions"])
        ctx = _FakeCtx(canvas)
        select_deckcraft_tab(ctx, {"tab": "Transitions"})
        self.assertEqual(len(canvas.clicks), 2)
        self.assertEqual(canvas.clicks[0], {"x": 20.0, "y": 18.0})

    def test_gallery_and_drag_and_file_validation(self):
        ctx = _FakeCtx(_FakeCanvas([]), dry_run=True)
        click_deckcraft_gallery(ctx, {"kind": "transition", "target": "fade"})
        drag_deckcraft_slide(ctx, {"from_x_pt": 10, "from_y_pt": 20, "to_x_pt": 100, "to_y_pt": 120})
        choose_deckcraft_file(ctx, {"path": "/tmp/sample.png"})
        with self.assertRaises(StepError):
            click_deckcraft_gallery(ctx, {"kind": "bogus", "target": "fade"})
        with self.assertRaises(StepError):
            drag_deckcraft_slide(ctx, {"from_x_pt": 10})
        with self.assertRaises(StepError):
            choose_deckcraft_file(ctx, {"path": ""})


if __name__ == "__main__":
    unittest.main()
