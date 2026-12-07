"""Observe the active PdfCraft canvas and aim browser input at its visible pages."""

from . import StepError, verb
from .assertions import assert_readonly_result


def canvas(ctx):
    frame = ctx.page.frame_locator('[data-testid="taoffice-craft"]:not([inert]) iframe[title="PdfCraft"]:visible')
    return frame.locator('canvas[data-host="page"]')


@verb("assert_pdfcraft_state")
def assert_state(ctx, expected):
    fields = {"name", "page_count", "dirty", "page", "selected_pages", "target_pages", "organize", "composer_open",
              "palette_open", "quick_tool"}
    if not isinstance(expected, dict) or not expected or set(expected) - fields:
        raise StepError("assert_pdfcraft_state expects visible document, page, tool or focus state")
    if ctx.dry_run:
        return
    target = canvas(ctx)

    def compare():
        actual = target.evaluate("""async () => {
            const {documents, active, palette_open, quick_tool} = await window.pdfcraft.docInspect();
            const document = documents.find(doc => doc.active);
            const targets = active?.selected_pages?.length ? active.selected_pages : active ? [active.page] : [];
            return {name: document?.name, page_count: document?.pages, dirty: document?.dirty,
                page: active?.page, selected_pages: active?.selected_pages, organize: active?.organize,
                composer_open: active?.comment_composer_open, palette_open, quick_tool, target_pages: targets};
        }""", timeout=8000)
        if any(actual.get(key) != value for key, value in expected.items()):
            raise StepError(f"PdfCraft expected {expected!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("click_pdfcraft_page")
def click_page(ctx, args):
    if (not isinstance(args, dict) or set(args) != {"page", "x", "y"}
            or type(args["page"]) is not int or args["page"] < 1
            or any(type(args[axis]) not in {int, float} or not 0 < args[axis] < 1 for axis in ("x", "y"))):
        raise StepError("click_pdfcraft_page expects a page number and relative x and y inside the page")
    if ctx.dry_run:
        return
    target = canvas(ctx)
    position = target.evaluate("""async (canvas, point) => {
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
    }""", args, timeout=2500)
    if not position:
        raise StepError(f"The requested point on PDF page {args['page']} is not visible")
    target.click(position=position)
