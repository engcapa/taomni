"""Tests for read-only PdfCraft browser inspection, click, and drag steps."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from qa_ui_auto.steps import StepError  # noqa: E402
from qa_ui_auto.steps.pdfcraft import assert_state, click_page, drag_page  # noqa: E402


class _FakeLocator:
    def __init__(self, responses):
        self._responses = list(responses)
        self.calls = []
        self.clicks = []

    def evaluate(self, script, arg=None, timeout=None):
        self.calls.append((script, arg, timeout))
        return self._responses.pop(0)

    def click(self, position=None):
        self.clicks.append(position)

    def bounding_box(self):
        return {"x": 100.0, "y": 50.0, "width": 800.0, "height": 600.0}


class _FakeMouse:
    def __init__(self):
        self.events = []

    def move(self, x, y, steps=None):
        self.events.append(("move", x, y, steps))

    def down(self):
        self.events.append(("down",))

    def up(self):
        self.events.append(("up",))


class _FakeCtx:
    def __init__(self, locator, dry_run=False):
        self.dry_run = dry_run
        self.mouse = _FakeMouse()
        frame = SimpleNamespace(locator=lambda _sel: locator)
        self.page = SimpleNamespace(
            frame_locator=lambda _sel: frame,
            mouse=self.mouse,
            wait_for_timeout=lambda ms: self.mouse.events.append(("wait", ms)),
        )


def _run_readonly(fn):
    return patch("qa_ui_auto.steps.pdfcraft.assert_readonly_result", side_effect=lambda _o, f: f())


class PdfCraftStepsTest(unittest.TestCase):
    def test_state_validation_rejects_unknown_fields(self):
        ctx = _FakeCtx(_FakeLocator([]), dry_run=True)
        with self.assertRaises(StepError):
            assert_state(ctx, {"bogus": True})
        with self.assertRaises(StepError):
            assert_state(ctx, {})

    def test_state_matches_zoom_fit_and_dialog(self):
        locator = _FakeLocator([
            {
                "name": "report.pdf",
                "page_count": 2,
                "dirty": False,
                "page": 1,
                "zoom_percent": 150,
                "fit": "Page",
                "layout": "Single",
                "dialog": "protect",
                "dialog_open": True,
                "quick_tool": "select",
            }
        ])
        ctx = _FakeCtx(locator)
        with _run_readonly(None):
            assert_state(ctx, {"zoom_percent": 150, "fit": "Page", "dialog_open": True, "dialog": "protect"})
        self.assertIn("zoom_percent", locator.calls[0][0])

    def test_state_fails_on_mismatch(self):
        ctx = _FakeCtx(_FakeLocator([{"zoom_percent": 100}]))
        with _run_readonly(None):
            with self.assertRaises(StepError):
                assert_state(ctx, {"zoom_percent": 150})

    def test_click_validation_and_position(self):
        ctx_dry = _FakeCtx(_FakeLocator([]), dry_run=True)
        with self.assertRaises(StepError):
            click_page(ctx_dry, {"page": 1, "x": 0, "y": 0.5})
        locator = _FakeLocator([{"x": 200.0, "y": 150.0}])
        ctx = _FakeCtx(locator)
        click_page(ctx, {"page": 2, "x": 0.25, "y": 0.5})
        self.assertEqual(locator.clicks, [{"x": 200.0, "y": 150.0}])
        invisible = _FakeCtx(_FakeLocator([None]))
        with self.assertRaises(StepError):
            click_page(invisible, {"page": 9, "x": 0.5, "y": 0.5})

    def test_drag_validation_rejects_bad_points(self):
        ctx = _FakeCtx(_FakeLocator([]), dry_run=True)
        for bad in (
            {"page": 1, "from": {"x": 0.1, "y": 0.2}},
            {"page": 0, "from": {"x": 0.1, "y": 0.2}, "to": {"x": 0.3, "y": 0.4}},
            {"page": 1, "from": {"x": 1, "y": 0.2}, "to": {"x": 0.3, "y": 0.4}},
            {"page": 1, "from": {"x": 0.1, "y": 0.2}, "to": {"x": 0.3}},
        ):
            with self.assertRaises(StepError):
                drag_page(ctx, bad)

    def test_drag_moves_mouse_between_page_points(self):
        locator = _FakeLocator([{"x": 80.0, "y": 60.0}, {"x": 240.0, "y": 180.0}])
        ctx = _FakeCtx(locator)
        with _run_readonly(None), patch("qa_ui_auto.steps.pdfcraft.time.sleep") as dwell:
            drag_page(ctx, {"page": 1, "from": {"x": 0.1, "y": 0.1}, "to": {"x": 0.3, "y": 0.3}})
        self.assertEqual([call.args for call in dwell.call_args_list], [(0.06,)] * 10)
        self.assertEqual(
            ctx.mouse.events,
            [
                ("move", 180.0, 110.0, None), ("wait", 120), ("down",), ("wait", 120),
                *(("move", 180.0 + 16 * i, 110.0 + 12 * i, None) for i in range(1, 11)),
                ("up",), ("wait", 150),
            ],
        )
        self.assertEqual(locator.calls[0][1], {"page": 1, "x": 0.1, "y": 0.1})
        self.assertEqual(locator.calls[1][1], {"page": 1, "x": 0.3, "y": 0.3})


if __name__ == "__main__":
    unittest.main()
