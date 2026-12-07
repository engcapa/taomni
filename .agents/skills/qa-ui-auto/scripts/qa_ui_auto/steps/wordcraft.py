"""Observe the active WordCraft canvas and aim browser input at visible page points."""

from __future__ import annotations

from typing import Any

from . import StepContext, StepError, verb
from .assertions import assert_readonly_result

_FRAME = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
_VIEWS = {
    "editor": {"backstage": False, "reading": False},
    "file": {"backstage": True},
    "view-tab": {"backstage": False, "tab": "View", "dirty": False},
    "layout-tab": {"backstage": False, "tab": "Layout", "dirty": False},
    "home-tab": {"backstage": False, "tab": "Home"},
    "review-tab": {"backstage": False, "tab": "Review"},
    "reading": {"backstage": False, "reading": True},
    "landscape": {"backstage": False, "reading": False, "landscape": True},
}
_PARA_FIELDS = {"index", "text", "left_indent_pt", "line_multiple", "style", "align", "run"}
_RUN_FIELDS = {"start", "end", "bold", "italic", "underline", "strike", "font", "size", "color"}
_LAYOUT_FIELDS = {"page_count", "paper_pt", "caret_page", "blank_pages", "page_numbers", "zoom"}
_STATE_FIELDS = {
    "story_kind",
    "selection_text",
    "dialog",
    "find_replacement",
    "comments_count",
    "comment_texts",
    "comment_absent",
    "track_changes",
    "revisions_count",
    "revision_texts",
    "part_texts",
    "block_texts",
    "table_cells",
    "dirty",
}


def _canvas(ctx: StepContext):
    return ctx.page.frame_locator(_FRAME).locator("canvas").first


def _validate_paragraph(args: Any) -> None:
    if (
        not isinstance(args, dict)
        or set(args) - _PARA_FIELDS
        or type(args.get("index")) is not int
        or args["index"] < 0
        or len(args) < 2
    ):
        raise StepError("assert_wordcraft_paragraph expects index and at least one paragraph assertion")
    run = args.get("run")
    if run is not None:
        if not isinstance(run, dict) or not run or set(run) - _RUN_FIELDS:
            raise StepError("assert_wordcraft_paragraph.run expects valid run range/property assertions")


def _validate_layout(args: Any) -> None:
    if not isinstance(args, dict) or not args or set(args) - _LAYOUT_FIELDS:
        raise StepError("assert_wordcraft_layout expects page_count, paper_pt, caret_page, blank_pages, page_numbers or zoom")


def _validate_state(args: Any) -> None:
    if not isinstance(args, dict) or not args or set(args) - _STATE_FIELDS:
        raise StepError("assert_wordcraft_state expects valid WordCraft document/UI state fields")


def _validate_page_click(args: Any) -> None:
    if not isinstance(args, dict):
        raise StepError("click_wordcraft_page expects page/x_pt/y_pt or balloon")
    if "balloon" in args:
        if set(args) != {"balloon"} or type(args["balloon"]) is not int or args["balloon"] < 0:
            raise StepError("click_wordcraft_page balloon expects a non-negative integer index")
        return
    allowed = {"page", "x_pt", "y_pt", "action"}
    if (
        set(args) - allowed
        or type(args.get("page")) is not int
        or args["page"] < 1
        or any(type(args.get(k)) not in {int, float} or args[k] < 0 for k in ("x_pt", "y_pt"))
        or args.get("action", "click") not in {"click", "double"}
    ):
        raise StepError("click_wordcraft_page expects page (>=1), x_pt, y_pt and optional action (click|double)")


def _matches_run(observed_runs: list[dict[str, Any]], expected: dict[str, Any]) -> bool:
    start = expected.get("start")
    end = expected.get("end")
    prop_checks = {k: v for k, v in expected.items() if k not in {"start", "end"}}

    def normalize(props: dict[str, Any]) -> dict[str, Any]:
        raw_color = props.get("color")
        if isinstance(raw_color, dict) and isinstance(raw_color.get("Rgb"), list) and len(raw_color["Rgb"]) == 3:
            color = "#" + "".join(f"{int(c):02X}" for c in raw_color["Rgb"])
        elif isinstance(raw_color, str):
            color = raw_color
        else:
            color = None
        size = props.get("size")
        underline = props.get("underline")
        return {
            "bold": bool(props.get("bold")),
            "italic": bool(props.get("italic")),
            "underline": bool(underline and underline != "none"),
            "strike": bool(props.get("strike")),
            "font": props.get("font"),
            "size": round(float(size), 2) if isinstance(size, (int, float)) else None,
            "color": color,
        }

    def matches(props: dict[str, Any]) -> bool:
        actual = normalize(props)
        return all(actual[key] == value for key, value in prop_checks.items())

    if start is None or end is None:
        return any(
            matches(run["props"])
            for run in observed_runs
            if (start is None or run["start"] == start) and (end is None or run["end"] == end)
        )
    if end <= start:
        return False

    # docInspect omits runs without direct formatting. Read the intervals that
    # intersect the requested byte range and check defaults only in real gaps.
    cursor = start
    for run in observed_runs:
        if run["end"] <= start or run["start"] >= end:
            continue
        if (cursor < run["start"] and not matches({})) or not matches(run["props"]):
            return False
        cursor = run["end"]
    return cursor >= end or matches({})


@verb("assert_wordcraft_view")
def wordcraft_view(ctx: StepContext, args: Any) -> None:
    if args not in _VIEWS:
        raise StepError("assert_wordcraft_view: unknown view")
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    inspect = """async () => {
        const { ui, view, dirty, pages } = await window.wordcraft.uiInspect();
        const [, , width, height] = pages[0] ?? [];
        return {backstage: ui.backstage, tab: ui.tab, reading: view.readMode, dirty, landscape: width > height};
    }"""
    expected = _VIEWS[args]

    def compare():
        actual = canvas.evaluate(inspect, timeout=8000)
        if any(actual.get(key) != value for key, value in expected.items()):
            raise StepError(f"WordCraft expected {expected!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("assert_wordcraft_paragraph")
def wordcraft_paragraph(ctx: StepContext, args: Any) -> None:
    _validate_paragraph(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    inspect = """async (_, index) => {
        const { blocks } = await window.wordcraft.docInspect();
        const paragraph = blocks[index];
        if (!paragraph) return null;
        const spacing = paragraph.props?.lineSpacing;
        return {
            text: paragraph.text,
            style: paragraph.style ?? "Normal",
            align: paragraph.props?.align ?? "left",
            left_indent_pt: paragraph.props?.indentLeft ?? 0,
            line_multiple: spacing?.rule === "multiple" ? spacing.value : null,
            runs: paragraph.runs ?? [],
        };
    }"""
    expected = {key: value for key, value in args.items() if key not in {"index", "run"}}
    run_expected = args.get("run")

    def compare():
        actual = canvas.evaluate(inspect, args["index"], timeout=8000)
        if actual is None:
            raise StepError(f"WordCraft paragraph {args['index']} does not exist")
        if any(actual.get(key) != value for key, value in expected.items()):
            raise StepError(f"WordCraft paragraph {args['index']} expected {expected!r}, observed {actual!r}")
        if run_expected is not None and not _matches_run(actual.get("runs") or [], run_expected):
            raise StepError(
                f"WordCraft paragraph {args['index']} expected run {run_expected!r}, observed runs {actual.get('runs')!r}"
            )
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("assert_wordcraft_layout")
def wordcraft_layout(ctx: StepContext, args: Any) -> None:
    _validate_layout(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    need_summary = bool(set(args) & {"blank_pages", "page_numbers"})
    inspect = """async (_, needSummary) => {
        const {pages, caret, scale, view} = await window.wordcraft.uiInspect();
        const caretIndex = caret ? pages.findIndex(([, y, , height]) => caret.y >= y && caret.y < y + height) : -1;
        const result = {
            page_count: pages.length,
            paper_pt: pages.map(([, , w, h]) => [Math.round(w / scale), Math.round(h / scale)]),
            caret_page: caretIndex >= 0 ? caretIndex + 1 : null,
            zoom: typeof view?.zoom === "number" ? Math.round(view.zoom * 100) / 100 : null,
        };
        if (needSummary) {
            const { pages: sheets } = await window.wordcraft.execute("document.layout", {});
            result.blank_pages = sheets.flatMap((sheet, index) => sheet.lines === 0 ? [index + 1] : []);
            result.page_numbers = sheets.map(sheet => sheet.number);
        }
        return result;
    }"""

    def compare():
        actual = canvas.evaluate(inspect, need_summary, timeout=8000)
        if any(actual.get(key) != value for key, value in args.items()):
            raise StepError(f"WordCraft layout expected {args!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("assert_wordcraft_state")
def wordcraft_state(ctx: StepContext, args: Any) -> None:
    _validate_state(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    want_comments = bool(set(args) & {"comments_count", "comment_texts", "comment_absent"})
    want_changes = bool(set(args) & {"revisions_count", "revision_texts"})
    inspect = """async (_, opts) => {
        const [ui, doc] = await Promise.all([
            window.wordcraft.uiInspect(),
            window.wordcraft.docInspect(),
        ]);
        const focusStory = doc.selection?.focus?.story;
        let storyKind = null;
        if (focusStory === "body") {
            storyKind = "body";
        } else if (focusStory && typeof focusStory === "object" && "part" in focusStory) {
            const part = (doc.parts || []).find(p => p.id === focusStory.part);
            storyKind = part?.kind ?? null;
        }
        const tableBlock = (doc.blocks || []).find(b => b.type === "table");
        const out = {
            story_kind: storyKind,
            selection_text: doc.selection?.text ?? "",
            dialog: ui.dialog?.dialog ?? null,
            find_replacement: ui.dialog?.dialog === "find" ? ui.dialog.replace : null,
            track_changes: Boolean(doc.trackChanges),
            part_texts: (doc.parts || []).map(p => String(p.text ?? "")),
            block_texts: (doc.blocks || []).filter(b => typeof b.text === "string").map(b => String(b.text)),
            table_cells: tableBlock?.cells ?? null,
            dirty: Boolean(ui.dirty),
        };
        if (opts.comments) {
            const list = await window.wordcraft.execute("review.comments", {});
            out.comments = list.map(comment => comment.text);
        }
        if (opts.changes) {
            const list = await window.wordcraft.execute("review.changes", {});
            out.revisions = list.map(revision => revision.text ?? "");
        }
        return out;
    }"""

    def compare():
        actual = canvas.evaluate(inspect, {"comments": want_comments, "changes": want_changes}, timeout=20000)
        for key, expected in args.items():
            if key == "comments_count":
                if len(actual.get("comments", [])) != expected:
                    raise StepError(f"WordCraft comments_count expected {expected}, observed {actual.get('comments')!r}")
            elif key == "comment_texts":
                texts = actual.get("comments", [])
                if any(not any(sub in item for item in texts) for sub in expected):
                    raise StepError(f"WordCraft comment_texts expected {expected!r}, observed {texts!r}")
            elif key == "comment_absent":
                texts = actual.get("comments", [])
                if any(any(sub in item for item in texts) for sub in expected):
                    raise StepError(f"WordCraft comment_absent forbade {expected!r}, observed {texts!r}")
            elif key == "revisions_count":
                if len(actual.get("revisions", [])) != expected:
                    raise StepError(f"WordCraft revisions_count expected {expected}, observed {actual.get('revisions')!r}")
            elif key == "revision_texts":
                texts = actual.get("revisions", [])
                if any(not any(sub in item for item in texts) for sub in expected):
                    raise StepError(f"WordCraft revision_texts expected {expected!r}, observed {texts!r}")
            elif key == "part_texts":
                texts = actual.get("part_texts", [])
                if any(not any(sub in item for item in texts) for sub in expected):
                    raise StepError(f"WordCraft part_texts expected {expected!r}, observed {texts!r}")
            elif key == "block_texts":
                texts = actual.get("block_texts", [])
                if any(not any(sub in item for item in texts) for sub in expected):
                    raise StepError(f"WordCraft block_texts expected {expected!r}, observed {texts!r}")
            else:
                if actual.get(key) != expected:
                    raise StepError(f"WordCraft state {key} expected {expected!r}, observed {actual.get(key)!r} (full={actual!r})")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("click_wordcraft_page")
def click_wordcraft_page(ctx: StepContext, args: Any) -> None:
    _validate_page_click(args)
    if ctx.dry_run:
        return
    canvas = _canvas(ctx)
    if "balloon" in args:
        def resolve_balloon():
            pos = canvas.evaluate(
                """async (el, index) => {
                    const state = await window.wordcraft.uiInspect();
                    const entry = state.balloons?.[index];
                    const winW = state.window?.[0], winH = state.window?.[1];
                    if (!entry?.rect || !winW || !winH) return null;
                    const [left, top, width, height] = entry.rect;
                    const bounds = el.getBoundingClientRect();
                    return {x: (left + width / 2) * bounds.width / winW, y: (top + height / 2) * bounds.height / winH};
                }""",
                args["balloon"],
                timeout=8000,
            )
            if not pos:
                raise StepError(f"WordCraft balloon {args['balloon']} is not visible")
            return pos

        position = None
        def capture():
            nonlocal position
            position = resolve_balloon()
            return True
        assert_readonly_result({"timeout_sec": 12}, capture)
        try:
            canvas.click(position=position, timeout=5000)
        except Exception:
            # A balloon near the canvas edge can fail Playwright's hit-target
            # checks on slower runners; the mouse event itself is still real.
            canvas.click(position=position, force=True)
        return
    position = canvas.evaluate(
        """async (el, point) => {
            const [state, layout] = await Promise.all([
                window.wordcraft.uiInspect(),
                window.wordcraft.execute("document.layout", {}),
            ]);
            const page = state.pages?.[point.page - 1];
            const sheet = layout.pages?.[point.page - 1];
            const clip = state.canvasRect;
            const winW = state.window?.[0], winH = state.window?.[1];
            if (!page || !sheet?.w || !clip || !winW || !winH) return null;
            if (point.x_pt >= sheet.w || point.y_pt >= sheet.h) return null;
            const scale = page[2] / sheet.w;
            const x = page[0] + point.x_pt * scale;
            const y = page[1] + point.y_pt * scale;
            const [left, top, width, height] = clip;
            if (x <= Math.max(0, left) || x >= Math.min(winW, left + width)
                || y <= Math.max(0, top) || y >= Math.min(winH, top + height)) return null;
            const bounds = el.getBoundingClientRect();
            return {x: x * bounds.width / winW, y: y * bounds.height / winH};
        }""",
        args,
        timeout=8000,
    )
    if not position:
        raise StepError(f"Requested WordCraft page {args['page']} point ({args['x_pt']}, {args['y_pt']}) is not visible")
    if args.get("action") == "double":
        canvas.dblclick(position=position)
    else:
        canvas.click(position=position)
