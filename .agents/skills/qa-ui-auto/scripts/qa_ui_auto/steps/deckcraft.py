"""Observe the active DeckCraft canvas and aim real browser clicks, drags, and file picks."""

from __future__ import annotations

from pathlib import Path
import time
from typing import Any

from . import StepContext, StepError, verb
from .assertions import assert_readonly_result

_FRAME = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
_TABS = ["File", "Home", "Insert", "Draw", "Design", "Transitions", "Animations", "Slide Show", "Record", "Review", "View"]
_STATE_FIELDS = {
    "tab",
    "transition",
    "animations_count",
    "animation_effects",
    "shapes_count",
    "has_connector",
    "has_picture",
    "selected_shapes",
    "selected_box",
    "showing",
    "show_slide",
    "show_step",
    "master_view",
    "dialog_open",
    "media_count",
    "dirty",
    "format",
}
_BOX_FIELDS = {"min_x", "max_x", "min_y", "max_y", "min_w", "max_w", "min_h", "max_h"}
_FORMAT_FIELDS = {"bold", "italic", "underline", "align", "bullet", "numbering"}


def _canvas(ctx: StepContext):
    return ctx.page.frame_locator(_FRAME).locator("canvas").first


def _validate_state(args: Any) -> None:
    if not isinstance(args, dict) or not args or set(args) - _STATE_FIELDS:
        raise StepError("assert_deckcraft_state expects valid DeckCraft document/UI state fields")
    box = args.get("selected_box")
    if box is not None and (not isinstance(box, dict) or not box or set(box) - _BOX_FIELDS):
        raise StepError("assert_deckcraft_state.selected_box expects min/max x, y, w, h bounds")
    fmt = args.get("format")
    if fmt is not None and (not isinstance(fmt, dict) or not fmt or set(fmt) - _FORMAT_FIELDS):
        raise StepError("assert_deckcraft_state.format expects bold, italic, underline, align, bullet, or numbering")


def _matches_box(actual: dict[str, Any] | None, expected: dict[str, Any]) -> bool:
    if not isinstance(actual, dict):
        return False
    checks = {
        "min_x": lambda b, v: b.get("x", -1e9) >= v,
        "max_x": lambda b, v: b.get("x", 1e9) <= v,
        "min_y": lambda b, v: b.get("y", -1e9) >= v,
        "max_y": lambda b, v: b.get("y", 1e9) <= v,
        "min_w": lambda b, v: b.get("w", -1e9) >= v,
        "max_w": lambda b, v: b.get("w", 1e9) <= v,
        "min_h": lambda b, v: b.get("h", -1e9) >= v,
        "max_h": lambda b, v: b.get("h", 1e9) <= v,
    }
    return all(checks[k](actual, v) for k, v in expected.items())


@verb("assert_deckcraft_state")
def deckcraft_state(ctx: StepContext, args: Any) -> None:
    _validate_state(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    want_slide = bool(set(args) & {"animations_count", "animation_effects", "shapes_count", "has_connector", "has_picture"})
    want_shape = bool(set(args) & {"selected_box", "format"})
    inspect = """async (_, opts) => {
        const api = window.deckcraft;
        const [ui, doc] = await Promise.all([api.uiInspect(), api.docInspect()]);
        const idx = doc.selection?.slide ?? 0;
        const slide = doc.slides?.[idx] ?? null;
        const targetKind = doc.selection?.target?.kind ?? (typeof doc.selection?.target === "string" ? doc.selection.target : "slides");
        const dialogs = ui.dialogs;
        const dialogOpen = Boolean(
            (Array.isArray(dialogs) && dialogs.length > 0)
            || (dialogs && typeof dialogs === "object" && (dialogs.top || (Array.isArray(dialogs.open) && dialogs.open.length > 0) || (Array.isArray(dialogs.dialogs) && dialogs.dialogs.length > 0)))
        );
        const out = {
            tab: ui.ui?.tab ?? null,
            transition: slide?.transition ?? null,
            animations_count: slide?.animations ?? 0,
            shapes_count: slide?.shapes ?? 0,
            selected_shapes: Array.isArray(doc.selection?.shapes) ? doc.selection.shapes.length : 0,
            showing: Boolean(ui.showing),
            show_slide: ui.showing ? Number(ui.showing.slide) + 1 : null,
            show_step: ui.showing ? Number(ui.showing.step ?? 0) : null,
            master_view: targetKind === "master" || targetKind === "layout",
            dialog_open: dialogOpen,
            media_count: Array.isArray(doc.media) ? doc.media.length : 0,
            dirty: Boolean(doc.dirty),
        };
        if (opts.slide) {
            const detail = await api.execute("slide.inspect", {index: idx});
            const shapes = Array.isArray(detail?.shapes) ? detail.shapes : [];
            const anims = Array.isArray(detail?.animations) ? detail.animations : [];
            out.shapes_count = shapes.length;
            out.has_connector = shapes.some(s => s?.kind === "connector");
            out.has_picture = shapes.some(s => s?.kind === "picture");
            out.animations_count = anims.length;
            out.animation_effects = anims.map(a => a?.effect ?? "");
        }
        if (opts.shape && out.selected_shapes > 0) {
            const info = await api.execute("shape.inspect", {});
            out.selected_box = info?.box ?? null;
            const para = info?.shape?.text?.paragraphs?.[0] ?? null;
            const runProps = para?.runs?.find(r => (r?.text ?? "").length > 0)?.props ?? para?.runs?.[0]?.props ?? {};
            const pProps = para?.props ?? {};
            const bullet = pProps?.bullet;
            const hasChar = Boolean(bullet && (typeof bullet === "object" && ("Char" in bullet || bullet.kind === "char" || "char" in bullet)));
            const hasNum = Boolean(bullet && (typeof bullet === "object" && ("AutoNum" in bullet || bullet.kind === "autoNum" || "scheme" in bullet)));
            const ul = runProps?.underline;
            out.format = {
                bold: Boolean(runProps?.bold),
                italic: Boolean(runProps?.italic),
                underline: Boolean(ul && ul !== "none"),
                align: typeof pProps?.align === "string" ? pProps.align.toLowerCase() : null,
                bullet: hasChar,
                numbering: hasNum,
            };
        }
        return out;
    }"""

    def compare():
        actual = canvas.evaluate(inspect, {"slide": want_slide, "shape": want_shape}, timeout=8000)
        for key, expected in args.items():
            if key == "selected_box":
                if not _matches_box(actual.get("selected_box"), expected):
                    raise StepError(f"DeckCraft selected_box expected {expected!r}, observed {actual.get('selected_box')!r}")
            elif key == "format":
                observed = actual.get("format") or {}
                if any(observed.get(k) != v for k, v in expected.items()):
                    raise StepError(f"DeckCraft format expected {expected!r}, observed {observed!r}")
            elif actual.get(key) != expected:
                raise StepError(f"DeckCraft state {key} expected {expected!r}, observed {actual.get(key)!r} (full={actual!r})")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("select_deckcraft_tab")
def select_deckcraft_tab(ctx: StepContext, args: Any) -> None:
    if not isinstance(args, dict) or set(args) != {"tab"} or args.get("tab") not in _TABS[1:]:
        raise StepError(f"select_deckcraft_tab expects {{tab}} in {_TABS[1:]!r}")
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    target = args["tab"]
    idx = _TABS.index(target)
    metrics = canvas.evaluate(
        """async (el) => {
            const ui = await window.deckcraft.uiInspect();
            const winW = ui?.window?.[0], winH = ui?.window?.[1];
            const b = el.getBoundingClientRect();
            return {scaleX: b.width / winW, scaleY: b.height / winH, tab: ui?.ui?.tab ?? null};
        }""",
        timeout=8000,
    )
    if metrics.get("tab") == target:
        return
    sx, sy = metrics["scaleX"], metrics["scaleY"]
    menu_pt = {"x": 20.0 * sx, "y": 18.0 * sy}
    for row_h in (22.0, 20.0, 24.0, 18.0):
        canvas.click(position=menu_pt)
        canvas.click(position={"x": 52.0 * sx, "y": (45.0 + idx * row_h) * sy})
        cur = canvas.evaluate("async () => (await window.deckcraft.uiInspect()).ui?.tab ?? null", timeout=8000)
        if cur == target:
            return
    raise StepError(f"select_deckcraft_tab could not switch DeckCraft ribbon to {target!r}")


@verb("click_deckcraft_gallery")
def click_deckcraft_gallery(ctx: StepContext, args: Any) -> None:
    """Click a visible DeckCraft ribbon gallery item (transition, animation, layout, or shape tool)."""
    if (
        not isinstance(args, dict)
        or set(args) != {"kind", "target"}
        or args.get("kind") not in {"transition", "animation", "layout", "shape"}
        or not isinstance(args.get("target"), str)
        or not args["target"]
    ):
        raise StepError("click_deckcraft_gallery expects {kind: transition|animation|layout|shape, target}")
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    kind = args["kind"]
    target = args["target"]
    scale = canvas.evaluate(
        """async (el) => {
            const ui = await window.deckcraft.uiInspect();
            const b = el.getBoundingClientRect();
            return {sx: b.width / ui.window[0], sy: b.height / ui.window[1]};
        }""",
        timeout=8000,
    )
    sx, sy = scale["sx"], scale["sy"]

    def poll(script, done):
        # The canvas applies a click on a later frame; poll briefly so a
        # lagging readback does not make us click the next tile as well.
        value = None
        for _ in range(15):
            value = canvas.evaluate(script, timeout=8000)
            if done(value):
                break
            time.sleep(0.1)
        return value

    if kind == "transition":
        for lx in (230.0, 180.0, 280.0, 330.0, 130.0):
            canvas.click(position={"x": lx * sx, "y": 106.0 * sy})
            cur = poll(
                "async () => { const d = await window.deckcraft.docInspect(); return d.slides[d.selection.slide]?.transition ?? null; }",
                lambda v: v == target,
            )
            if cur == target:
                return
        raise StepError(f"click_deckcraft_gallery could not apply transition {target!r}")

    if kind == "animation":
        candidates = (128.0, 182.0, 236.0, 290.0) if target == "appear" else (182.0, 128.0, 236.0, 290.0)
        for lx in candidates:
            canvas.click(position={"x": lx * sx, "y": 106.0 * sy})
            effects = poll(
                """async () => {
                    const d = await window.deckcraft.docInspect();
                    const s = await window.deckcraft.execute("slide.inspect", {index: d.selection.slide});
                    return (s.animations || []).map(a => a.effect);
                }""",
                lambda v: target in (v or []),
            )
            if target in (effects or []):
                return
        raise StepError(f"click_deckcraft_gallery could not apply animation {target!r}")

    if kind == "layout":
        # Open Home -> Slides -> Layout button (immediately right of New Slide at x=196) then pick matching tile.
        for btn_x in (256.0, 240.0, 272.0):
            canvas.click(position={"x": btn_x * sx, "y": 90.0 * sy})
            for tx in (380.0, 280.0, 480.0):
                canvas.click(position={"x": tx * sx, "y": 177.0 * sy})
                cur = poll(
                    "async () => { const d = await window.deckcraft.docInspect(); return d.slides[d.selection.slide]?.layout ?? null; }",
                    lambda v: v == target,
                )
                if cur == target:
                    return
        raise StepError(f"click_deckcraft_gallery could not apply slide layout {target!r}")

    # kind == "shape": open Insert -> Shapes menu and select preset tool.
    # Coordinates measured from the current ribbon: Shapes button centre near
    # (392, 109); popup icon grid starts near (385, 191) with ~24x28 pitch.
    for btn_x in (392.0, 405.0, 380.0, 356.0):
        canvas.click(position={"x": btn_x * sx, "y": 109.0 * sy})
        # Lines / Basic Shapes tile rows appear in the popup below the Shapes button.
        for ty in (159.0, 183.0, 207.0, 231.0, 255.0, 279.0, 303.0, 327.0, 351.0, 375.0, 399.0, 423.0):
            for dx in (23.0, 51.0, 79.0, 107.0, 135.0, 163.0, 191.0, 219.0):
                canvas.click(position={"x": (btn_x + dx - 30.0) * sx, "y": (ty + 32) * sy})
                tool = None
                for _ in range(5):
                    tool = canvas.evaluate("async () => (await window.deckcraft.uiInspect()).tool", timeout=8000)
                    if isinstance(tool, dict) and (tool.get("preset") == target
                                                    or (isinstance(tool.get("Shape"), dict) and tool["Shape"].get("preset") == target)):
                        break
                    time.sleep(0.15)
                if isinstance(tool, dict) and tool.get("preset") == target:
                    return
                if isinstance(tool, dict) and isinstance(tool.get("Shape"), dict) and tool["Shape"].get("preset") == target:
                    return
                # Reopen Shapes popup if clicking selected another tool and dismissed it.
                canvas.click(position={"x": btn_x * sx, "y": 109.0 * sy})
    raise StepError(f"click_deckcraft_gallery could not activate shape tool {target!r}")


@verb("drag_deckcraft_slide")
def drag_deckcraft_slide(ctx: StepContext, args: Any) -> None:
    """Drag across the active DeckCraft slide in slide points using real mouse events."""
    allowed = {"from_x_pt", "from_y_pt", "to_x_pt", "to_y_pt"}
    if not isinstance(args, dict) or set(args) != allowed or any(type(args[k]) not in {int, float} for k in allowed):
        raise StepError("drag_deckcraft_slide expects numeric from_x_pt, from_y_pt, to_x_pt, to_y_pt")
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    pts = canvas.evaluate(
        """async (el, a) => {
            const [ui, doc] = await Promise.all([window.deckcraft.uiInspect(), window.deckcraft.docInspect()]);
            const sr = ui.slideRect, ss = doc.slideSize, win = ui.window;
            if (!sr || !ss || !win) return null;
            const b = el.getBoundingClientRect();
            const map = (xpt, ypt) => ({
                x: b.left + (sr[0] + xpt * sr[2] / ss[0]) * b.width / win[0],
                y: b.top + (sr[1] + ypt * sr[3] / ss[1]) * b.height / win[1],
            });
            return {start: map(a.from_x_pt, a.from_y_pt), end: map(a.to_x_pt, a.to_y_pt)};
        }""",
        args,
        timeout=8000,
    )
    if not pts:
        raise StepError("drag_deckcraft_slide: DeckCraft slide rectangle is unavailable")
    frame_box = ctx.page.locator(_FRAME).first.bounding_box()
    if not frame_box:
        raise StepError("drag_deckcraft_slide: DeckCraft iframe is not visible")
    sx = frame_box["x"] + pts["start"]["x"]
    sy = frame_box["y"] + pts["start"]["y"]
    ex = frame_box["x"] + pts["end"]["x"]
    ey = frame_box["y"] + pts["end"]["y"]
    ctx.page.mouse.move(sx, sy)
    ctx.page.mouse.down()
    ctx.page.mouse.move(ex, ey, steps=10)
    ctx.page.mouse.up()


@verb("choose_deckcraft_file")
def choose_deckcraft_file(ctx: StepContext, args: Any) -> None:
    """Trigger the active DeckCraft palette/menu entry with Enter and answer the browser file chooser."""
    if not isinstance(args, dict) or set(args) != {"path"} or not isinstance(args.get("path"), str) or not args["path"]:
        raise StepError("choose_deckcraft_file expects {path}")
    if ctx.dry_run:
        return
    file_path = Path(args["path"])
    if not file_path.is_file():
        raise StepError(f"choose_deckcraft_file: missing file {file_path}")
    with ctx.page.expect_file_chooser(timeout=15000) as chooser_info:
        ctx.page.keyboard.press("Enter")
    chooser_info.value.set_files(str(file_path))
