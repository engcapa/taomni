"""Observe the active GridCraft canvas and aim browser clicks at PivotTable field checkboxes."""

from __future__ import annotations

import re
from typing import Any

from . import StepContext, StepError, verb
from .assertions import assert_readonly_result

_FRAME = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
_CELL_RE = re.compile(r"^[A-Z]+[1-9][0-9]*$")
_STATE_FIELDS = {
    "active_sheet",
    "sheet_count",
    "active_cell",
    "selection",
    "autofilter",
    "charts_count",
    "chart_kinds",
    "tables_count",
    "table_names",
    "pivots_count",
    "pivot_ranges",
    "dialog",
    "dialog_tab",
    "find_what",
    "find_with",
    "message_text",
    "dirty",
}
_CELL_FIELDS = {"cell", "sheet", "text", "value", "formula", "style", "merge", "picture"}


def _canvas(ctx: StepContext):
    return ctx.page.frame_locator(_FRAME).locator("canvas").first


def _validate_state(args: Any) -> None:
    if not isinstance(args, dict) or not args or set(args) - _STATE_FIELDS:
        raise StepError("assert_gridcraft_state expects valid GridCraft document/UI state fields")


def _validate_cell(args: Any) -> None:
    if (
        not isinstance(args, dict)
        or set(args) - _CELL_FIELDS
        or not isinstance(args.get("cell"), str)
        or not _CELL_RE.match(args["cell"])
        or len({k for k in args if k not in {"cell", "sheet"}}) < 1
    ):
        raise StepError("assert_gridcraft_cell expects cell address and at least one of text, value, or formula")
    if "sheet" in args and (not isinstance(args["sheet"], str) or not args["sheet"]):
        raise StepError("assert_gridcraft_cell.sheet expects a non-empty sheet name")
    if "merge" in args and args["merge"] is not None and not isinstance(args["merge"], str):
        raise StepError("assert_gridcraft_cell.merge expects a range string or null")
    if "picture" in args:
        picture = args["picture"]
        if (
            not isinstance(picture, dict)
            or not picture
            or set(picture) - {"mime", "alt", "bytes"}
            or any(type(v) not in {str, int} for v in picture.values())
        ):
            raise StepError("assert_gridcraft_cell.picture expects a subset of {mime, alt, bytes}")
    if "style" in args:
        style = args["style"]
        if (
            not isinstance(style, dict)
            or not style
            or any(
                not isinstance(path, str)
                or not path
                or any(not segment or not all(c.isalnum() or c == "_" for c in segment) for segment in path.split("."))
                or type(value) not in {str, bool, int, float, dict, list}
                for path, value in style.items()
            )
        ):
            raise StepError("assert_gridcraft_cell.style expects {dotted.path: scalar or expected JSON} style expectations")


def _validate_pivot_field(args: Any) -> None:
    if (
        not isinstance(args, dict)
        or set(args) != {"field"}
        or not isinstance(args.get("field"), str)
        or not args["field"].strip()
    ):
        raise StepError("click_gridcraft_pivot_field expects {field: '<name>'}")


@verb("assert_gridcraft_state")
def gridcraft_state(ctx: StepContext, args: Any) -> None:
    _validate_state(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    want_pivots = bool(set(args) & {"pivots_count", "pivot_ranges"})
    inspect = """async (_, wantPivots) => {
        const [ui, doc] = await Promise.all([
            window.gridcraft.uiInspect(),
            window.gridcraft.docInspect(),
        ]);
        const sheet = doc.sheets?.[doc.activeSheet] ?? null;
        const out = {
            active_sheet: sheet?.name ?? null,
            sheet_count: Array.isArray(doc.sheets) ? doc.sheets.length : 0,
            active_cell: doc.activeCell ?? null,
            selection: doc.selection ?? null,
            autofilter: sheet?.autofilter ?? null,
            charts_count: Array.isArray(sheet?.charts) ? sheet.charts.length : 0,
            chart_kinds: (sheet?.charts ?? []).map(c => c.kind),
            tables_count: Array.isArray(sheet?.tables) ? sheet.tables.length : 0,
            table_names: (sheet?.tables ?? []).map(t => t.name),
            dialog: ui.dialog?.name ?? null,
            dialog_tab: ui.dialog?.tab ?? null,
            find_what: ui.dialog?.values?.what ?? "",
            find_with: ui.dialog?.values?.with ?? "",
            message_text: ui.message?.text ?? null,
            dirty: Boolean(doc.dirty),
        };
        if (wantPivots) {
            const pivots = await window.gridcraft.execute("pivot.list", {});
            const list = Array.isArray(pivots) ? pivots : [];
            out.pivots_count = list.length;
            out.pivot_ranges = list.map(p => p.range ?? "");
        }
        return out;
    }"""

    def compare():
        actual = canvas.evaluate(inspect, want_pivots, timeout=8000)
        for key, expected in args.items():
            if actual.get(key) != expected:
                raise StepError(
                    f"GridCraft state {key} expected {expected!r}, observed {actual.get(key)!r} (full={actual!r})"
                )
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("assert_gridcraft_cell")
def gridcraft_cell(ctx: StepContext, args: Any) -> None:
    _validate_cell(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    params: dict[str, Any] = {"cell": args["cell"]}
    if "sheet" in args:
        params["sheet"] = args["sheet"]
    inspect = """async (_, params) => {
        const res = await window.gridcraft.execute("cell.get", params);
        return {
            cell: res?.cell ?? null,
            text: res?.text ?? "",
            value: res?.value ?? null,
            formula: res?.formula ?? null,
            style: res?.style ?? null,
            merge: res?.merge ?? null,
            picture: res?.picture ?? null,
        };
    }"""
    expected = {k: v for k, v in args.items() if k not in {"cell", "sheet"}}

    def matches(actual: Any) -> bool:
        for key, value in expected.items():
            if key == "picture":
                picture = actual.get("picture")
                if not isinstance(picture, dict) or any(picture.get(k) != v for k, v in value.items()):
                    return False
                continue
            if key != "style":
                if actual.get(key) != value:
                    return False
                continue
            for path, want in value.items():
                node = actual.get("style")
                for segment in path.split("."):
                    node = node.get(segment) if isinstance(node, dict) else None
                if node != want:
                    return False
        return True

    def compare():
        actual = canvas.evaluate(inspect, params, timeout=8000)
        if not matches(actual):
            raise StepError(f"GridCraft cell {params} expected {expected!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


def _cell_center(ctx: StepContext, cell: str, control: bool = False) -> tuple[float, float]:
    canvas = _canvas(ctx)
    geometry = canvas.evaluate(
        """async (_, payload) => {
            const [info, ui] = await Promise.all([
                window.gridcraft.request("ui.cell.click", payload.params),
                window.gridcraft.uiInspect(),
            ]);
            return {center: info, window: ui?.window ?? null};
        }""",
        {"params": {"cell": cell, **({"ctrl": True, "cmd": True} if control else {})}},
        timeout=8000,
    )
    center = geometry.get("center") if isinstance(geometry, dict) else None
    window = geometry.get("window") if isinstance(geometry, dict) else None
    if (
        not isinstance(center, dict)
        or type(center.get("x")) not in {int, float}
        or type(center.get("y")) not in {int, float}
        or not isinstance(window, list)
        or len(window) != 2
        or any(type(v) not in {int, float} or v <= 0 for v in window)
    ):
        raise StepError(f"GridCraft cell {cell!r} has no on-canvas centre: {geometry!r}")
    return float(center["x"]), float(center["y"])


def _scaled_point(ctx: StepContext, cell: str, control: bool = False) -> tuple[float, float]:
    canvas = _canvas(ctx)
    box = canvas.bounding_box()
    if not box:
        raise StepError("The GridCraft canvas has no layout box")
    # ui.cell.click reports the cell centre in egui points; the canvas CSS box
    # scales it to element-relative pixels for the real pointer.
    center_x, center_y = _cell_center(ctx, cell, control)
    info = canvas.evaluate("async () => (await window.gridcraft.uiInspect())?.window ?? null", timeout=8000)
    if not isinstance(info, list) or len(info) != 2 or any(type(v) not in {int, float} or v <= 0 for v in info):
        raise StepError(f"GridCraft window size unavailable for cell {cell!r}: {info!r}")
    return center_x * box["width"] / info[0], center_y * box["height"] / info[1]


@verb("activate_gridcraft_sheet")
def activate_sheet(ctx: StepContext, args: Any) -> None:
    """Activate a worksheet by name (the sheet-tab click, including mid-edit pointing)."""
    if (
        not isinstance(args, dict)
        or set(args) != {"sheet"}
        or not isinstance(args.get("sheet"), str)
        or not args["sheet"]
    ):
        raise StepError("activate_gridcraft_sheet expects {sheet: '<name>'}")
    if ctx.dry_run:
        return
    _canvas(ctx).evaluate(
        """async (_, sheet) => {
            await window.gridcraft.execute("sheet.activate", {sheet});
        }""",
        args["sheet"],
        timeout=8000,
    )


@verb("click_gridcraft_cell")
def click_cell(ctx: StepContext, args: Any) -> None:
    """Click a cell centre on the active sheet (also how formula pointing picks a reference).

    With control: true the click carries the platform command modifier, which
    appends the reference as a new formula argument instead of replacing the
    pointed one.
    """
    if (
        not isinstance(args, dict)
        or set(args) - {"cell", "control", "button"}
        or "cell" not in args
        or not isinstance(args.get("cell"), str)
        or not _CELL_RE.match(args["cell"])
        or ("control" in args and type(args["control"]) is not bool)
        or ("button" in args and args["button"] not in {"left", "right"})
    ):
        raise StepError("click_gridcraft_cell expects {cell: '<address>', control?: bool, button?: left|right}")
    if ctx.dry_run:
        return
    position = _scaled_point(ctx, args["cell"], bool(args.get("control")))
    options: dict[str, Any] = {}
    if args.get("control"):
        import platform

        options["modifiers"] = ["Meta"] if platform.system() == "Darwin" else ["Control"]
    if args.get("button") == "right":
        options["button"] = "right"
    _canvas(ctx).click(position={"x": position[0], "y": position[1]}, **options)  # type: ignore[arg-type]


@verb("drag_gridcraft_cells")
def drag_cells(ctx: StepContext, args: Any) -> None:
    """Drag from one cell centre to another on the active sheet (pointing a range, for one)."""
    if (
        not isinstance(args, dict)
        or set(args) != {"from", "to"}
        or any(not isinstance(args.get(k), str) or not _CELL_RE.match(args[k]) for k in ("from", "to"))
    ):
        raise StepError("drag_gridcraft_cells expects {from: '<address>', to: '<address>'}")
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    box = canvas.bounding_box()
    if not box:
        raise StepError("The GridCraft canvas has no layout box")
    start = _scaled_point(ctx, args["from"])
    end = _scaled_point(ctx, args["to"])
    mouse = ctx.page.mouse
    mouse.move(box["x"] + start[0], box["y"] + start[1])
    mouse.down()
    mouse.move(box["x"] + end[0], box["y"] + end[1], steps=12)
    mouse.up()


@verb("click_gridcraft_pivot_field")
def click_gridcraft_pivot_field(ctx: StepContext, args: Any) -> None:
    """Click a field checkbox inside GridCraft's right-hand PivotTable Fields pane."""
    _validate_pivot_field(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    field_name = args["field"]
    locate = """async (el, target) => {
        const [ui, info] = await Promise.all([
            window.gridcraft.uiInspect(),
            window.gridcraft.execute("pivot.fields", {}),
        ]);
        const fields = info?.fields ?? [];
        const idx = fields.findIndex(f => f?.name === target);
        const grid = ui?.grid;
        const winW = ui?.window?.[0], winH = ui?.window?.[1];
        if (idx < 0 || !grid || !winW || !winH) return null;
        const paneLeft = winW - 280.0;
        const paneTop = grid[1] - 21.0;
        const bounds = el.getBoundingClientRect();
        const scaleX = bounds.width / winW;
        const scaleY = bounds.height / winH;
        const wasOn = Array.isArray(fields[idx].areas) && fields[idx].areas.length > 0;
        return {
            wasOn,
            points: [0, -6, 6].map(dy => ({
                x: (paneLeft + 28.0) * scaleX,
                y: (paneTop + 72.0 + idx * 26.0 + dy) * scaleY,
            })),
        };
    }"""
    check = """async (_, target) => {
        const info = await window.gridcraft.execute("pivot.fields", {});
        const entry = (info?.fields ?? []).find(f => f?.name === target);
        return Boolean(entry && Array.isArray(entry.areas) && entry.areas.length > 0);
    }"""

    plan: dict[str, Any] = {}

    def resolve():
        res = canvas.evaluate(locate, field_name, timeout=8000)
        if not res:
            raise StepError(f"GridCraft PivotTable field {field_name!r} is not available in the active pane")
        plan.clear()
        plan.update(res)
        return True

    assert_readonly_result({"timeout_sec": 12}, resolve)
    before = bool(plan["wasOn"])
    for point in plan["points"]:
        canvas.click(position=point)
        after = canvas.evaluate(check, field_name, timeout=8000)
        if after != before:
            return
    raise StepError(f"Clicking GridCraft PivotTable field {field_name!r} did not toggle its assignment")
