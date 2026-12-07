"""Tests for read-only GridCraft browser inspection and pivot field click steps."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from qa_ui_auto.steps import StepError  # noqa: E402
from qa_ui_auto.steps.gridcraft import (  # noqa: E402
    click_gridcraft_pivot_field,
    gridcraft_cell,
    gridcraft_state,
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


class GridCraftStepsTest(unittest.TestCase):
    def test_state_validation_rejects_unknown_fields(self):
        ctx = _FakeCtx(_FakeCanvas([]), dry_run=True)
        with self.assertRaises(StepError):
            gridcraft_state(ctx, {"bogus": True})
        with self.assertRaises(StepError):
            gridcraft_state(ctx, {})

    def test_state_matches_expected_fields_and_requests_pivots_only_when_needed(self):
        canvas = _FakeCanvas([
            {
                "active_sheet": "Totals",
                "autofilter": "A1:C3",
                "charts_count": 1,
                "chart_kinds": ["ColumnClustered"],
                "pivots_count": 1,
                "dirty": True,
            }
        ])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.gridcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            gridcraft_state(
                ctx,
                {
                    "active_sheet": "Totals",
                    "autofilter": "A1:C3",
                    "charts_count": 1,
                    "chart_kinds": ["ColumnClustered"],
                    "pivots_count": 1,
                    "dirty": True,
                },
            )
        self.assertTrue(canvas.calls[0][1])

    def test_state_matches_modal_message_text(self):
        canvas = _FakeCanvas([
            {"message_text": "macros (VBA project) were kept but not executed"}
        ])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.gridcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            gridcraft_state(ctx, {"message_text": "macros (VBA project) were kept but not executed"})
        self.assertIn("ui.message", canvas.calls[0][0])

    def test_state_fails_on_mismatch(self):
        canvas = _FakeCanvas([{"active_sheet": "Totals", "charts_count": 0}])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.gridcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            with self.assertRaises(StepError):
                gridcraft_state(ctx, {"charts_count": 1})

    def test_cell_validation_and_assertion(self):
        ctx_dry = _FakeCtx(_FakeCanvas([]), dry_run=True)
        with self.assertRaises(StepError):
            gridcraft_cell(ctx_dry, {"cell": "A1"})
        with self.assertRaises(StepError):
            gridcraft_cell(ctx_dry, {"cell": "bad!", "text": "1"})

        canvas = _FakeCanvas([{"cell": "C2", "text": "-42", "value": -42, "formula": "=B2*2"}])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.gridcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            gridcraft_cell(ctx, {"cell": "C2", "sheet": "Totals", "text": "-42", "formula": "=B2*2"})
        self.assertEqual(canvas.calls[0][1], {"cell": "C2", "sheet": "Totals"})

    def test_click_pivot_field_toggles_and_verifies(self):
        canvas = _FakeCanvas([
            {"wasOn": False, "points": [{"x": 748.0, "y": 150.0}, {"x": 748.0, "y": 144.0}]},
            True,
        ])
        ctx = _FakeCtx(canvas)
        with patch("qa_ui_auto.steps.gridcraft.assert_readonly_result", side_effect=lambda _o, fn: fn()):
            click_gridcraft_pivot_field(ctx, {"field": "Region"})
        self.assertEqual(canvas.clicks, [{"x": 748.0, "y": 150.0}])


if __name__ == "__main__":
    unittest.main()
