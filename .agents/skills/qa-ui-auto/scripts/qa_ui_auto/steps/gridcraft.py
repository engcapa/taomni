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
_CELL_FIELDS = {"cell", "sheet", "text", "value", "formula"}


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
        };
    }"""
    expected = {k: v for k, v in args.items() if k not in {"cell", "sheet"}}

    def compare():
        actual = canvas.evaluate(inspect, params, timeout=8000)
        if any(actual.get(key) != value for key, value in expected.items()):
            raise StepError(f"GridCraft cell {params} expected {expected!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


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
