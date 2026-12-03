"""Pixel checks for the right-aligned list in the PowerPoint review fixture."""
from __future__ import annotations

import json

from .steps import StepError
from .steps.assertions import assert_readonly_result


_READ_PREVIEW = """() => {
    const image = document.querySelector('img[data-testid="taoffice-ppt-preview"][data-image-ready="true"]');
    if (!image?.naturalWidth) return null;
    const canvas = document.createElement("canvas");
    canvas.width = 400;
    canvas.height = 225;
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.drawImage(image, 0, 0, 400, 225);
    // The paragraph is between the title and the diagram/table in slide 1.
    const ink = (left, width) => {
        const pixels = ctx.getImageData(left, 52, width, 16).data;
        let count = 0;
        for (let index = 0; index < pixels.length; index += 4) {
            if (pixels[index] < 115 && pixels[index + 3] > 160) count++;
        }
        return count;
    };
    return {left: ink(18, 168), right: ink(232, 148)};
}"""


def _observe(ctx, evaluate):
    observed = None

    def right_aligned():
        nonlocal observed
        observed = evaluate()
        return observed is not None and observed["left"] < 3 and observed["right"] >= 20

    try:
        assert_readonly_result({"timeout_sec": 12}, right_aligned)
    except StepError as error:
        raise StepError(f"Numbered paragraph should paint on the right: {observed}") from error
    finally:
        (ctx.case_dir / "ppt-list-preview-ink.json").write_text(
            json.dumps(observed) + "\n", encoding="utf-8"
        )


def browser(ctx, args):
    if not ctx.dry_run:
        _observe(ctx, lambda: ctx.page.evaluate(_READ_PREVIEW))


def native(ctx, args):
    if not getattr(ctx, "dry_run", False):
        _observe(ctx, lambda: ctx.session.execute(f"return ({_READ_PREVIEW})();"))
    return "PowerPoint numbered paragraph preview aligned right"
