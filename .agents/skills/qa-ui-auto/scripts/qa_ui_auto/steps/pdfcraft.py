"""Observe the active PdfCraft canvas and aim browser input at its visible pages."""

import time

from . import StepError, verb
from .assertions import assert_readonly_result


def canvas(ctx):
    frame = ctx.page.frame_locator('[data-testid="taoffice-craft"]:not([inert]) iframe[title="PdfCraft"]:visible')
    return frame.locator('canvas[data-host="page"]')


@verb("assert_pdfcraft_state")
def assert_state(ctx, expected):
    fields = {"name", "page_count", "dirty", "page", "selected_pages", "target_pages", "organize", "composer_open",
              "palette_open", "quick_tool", "zoom_percent", "fit", "layout", "dialog", "dialog_open",
              "text_ready", "text_selected"}
    if not isinstance(expected, dict) or not expected or set(expected) - fields:
        raise StepError("assert_pdfcraft_state expects visible document, page, tool or focus state")
    if ctx.dry_run:
        return
    target = canvas(ctx)

    def compare():
        actual = target.evaluate("""async () => {
            const {documents, active, palette_open, quick_tool, dialog} = await window.pdfcraft.docInspect();
            const document = documents.find(doc => doc.active);
            const targets = active?.selected_pages?.length ? active.selected_pages : active ? [active.page] : [];
            return {name: document?.name, page_count: document?.pages, dirty: document?.dirty,
                page: active?.page, selected_pages: active?.selected_pages, organize: active?.organize,
                text_ready: active?.text_ready, text_glyphs: active?.text_glyphs, text_selected: active?.text_selected,
                composer_open: active?.comment_composer_open, palette_open, quick_tool, target_pages: targets,
                zoom_percent: active?.zoom_percent, fit: active?.fit, layout: active?.layout,
                dialog: dialog ?? null, dialog_open: dialog != null};
        }""", timeout=20000)
        if any(actual.get(key) != value for key, value in expected.items()):
            raise StepError(f"PdfCraft expected {expected!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 25}, compare)


_PAGE_POINT_JS = """async (canvas, point) => {
    const state = await window.pdfcraft.docInspect();
    const page = state.active?.pages_on_screen.find(entry => entry.page === point.page);
    const width = state.window?.width, height = state.window?.height;
    if (!page || !width || !height) return null;
    const [left, top, right, bottom] = page.rect;
    const x = left + point.x * (right - left), y = top + point.y * (bottom - top);
    const [x0, y0, x1, y1] = state.active.viewport;
    if (x <= x0 || x >= x1 || y <= y0 || y >= y1) return null;
    const bounds = canvas.getBoundingClientRect();
    return {x: x * bounds.width / width, y: y * bounds.height / height};
}"""


def _validate_point(point, label):
    if (not isinstance(point, dict) or set(point) != {"x", "y"}
            or any(type(point[axis]) not in {int, float} or not 0 < point[axis] < 1 for axis in ("x", "y"))):
        raise StepError(f"{label} expects relative x and y inside the page")


@verb("click_pdfcraft_page")
def click_page(ctx, args):
    if (not isinstance(args, dict) or set(args) - {"page", "x", "y", "action"}
            or not {"page", "x", "y"} <= set(args)
            or type(args["page"]) is not int or args["page"] < 1
            or args.get("action", "click") not in {"click", "double"}
            or any(type(args[axis]) not in {int, float} or not 0 < args[axis] < 1 for axis in ("x", "y"))):
        raise StepError("click_pdfcraft_page expects a page number and relative x and y inside the page")
    if ctx.dry_run:
        return
    target = canvas(ctx)
    position = target.evaluate(_PAGE_POINT_JS, args, timeout=2500)
    if not position:
        raise StepError(f"The requested point on PDF page {args['page']} is not visible")
    if args.get("action") == "double":
        target.dblclick(position=position)
    else:
        target.click(position=position)


@verb("drag_pdfcraft_page")
def drag_page(ctx, args):
    if (not isinstance(args, dict) or set(args) != {"page", "from", "to"}
            or type(args["page"]) is not int or args["page"] < 1):
        raise StepError("drag_pdfcraft_page expects {page, from: {x, y}, to: {x, y}} on one visible page")
    _validate_point(args["from"], "drag_pdfcraft_page from")
    _validate_point(args["to"], "drag_pdfcraft_page to")
    if ctx.dry_run:
        return
    page = args["page"]
    target = canvas(ctx)
    plan: dict[str, dict] = {}

    def resolve():
        points = target.evaluate(_PAGE_POINT_JS, {"page": page, **args["from"]}, timeout=8000)
        if not points:
            raise StepError(f"The drag start on PDF page {page} is not visible")
        plan["from"] = points
        points = target.evaluate(_PAGE_POINT_JS, {"page": page, **args["to"]}, timeout=8000)
        if not points:
            raise StepError(f"The drag end on PDF page {page} is not visible")
        plan["to"] = points
        return True

    assert_readonly_result({"timeout_sec": 12}, resolve)
    box = target.bounding_box()
    if not box:
        raise StepError("The PdfCraft canvas has no layout box")
    mouse = ctx.page.mouse
    start_x, start_y = box["x"] + plan["from"]["x"], box["y"] + plan["from"]["y"]
    end_x, end_y = box["x"] + plan["to"]["x"], box["y"] + plan["to"]["y"]
    mouse.move(start_x, start_y)
    # Let the canvas hit-test the first glyph before the drag starts.
    ctx.page.wait_for_timeout(120)
    mouse.down()
    ctx.page.wait_for_timeout(120)
    # Glyph selection needs the pointer to dwell across frames as it crosses
    # glyphs; one fast move coalesces into a single frame and selects nothing.
    for i in range(1, 11):
        t = i / 10
        mouse.move(start_x + (end_x - start_x) * t, start_y + (end_y - start_y) * t)
        time.sleep(0.06)
    mouse.up()
    ctx.page.wait_for_timeout(150)
