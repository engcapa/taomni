"""Browser file-open fixture operations and observations."""
import json
from typing import Any

from . import StepContext, StepError, verb


@verb("measure_workspace_file_open")
def measure(ctx: StepContext, args: Any) -> None:
    from ..file_open_probe import run, validate
    validate(args)
    if not ctx.dry_run:
        run(ctx, args)


@verb("assert_html_local_assets")
def local_asset_pixels(ctx: StepContext, args: Any) -> None:
    from ..html_asset_observation import observe
    observe(ctx, args, "browser")


@verb("assert_cancelled_local_grant")
def cancelled_grant(ctx: StepContext, args: Any) -> None:
    from ..local_grant_observation import run
    run(ctx, args, "browser")


@verb("assert_file_open_bytes")
def file_bytes(ctx: StepContext, args: Any) -> None:
    from ..file_open_observation import run
    run(ctx, args, mode="browser")


@verb("assert_office_package")
def office_package(ctx: StepContext, args: Any) -> None:
    from ..office_package import browser

    if not ctx.dry_run:
        browser(ctx, args)


@verb("assert_export_quality")
def export_quality(ctx: StepContext, args: Any) -> None:
    from ..export_quality import browser

    browser(ctx, args)


@verb("assert_gridcraft_editor")
def gridcraft_editor(ctx: StepContext, args: Any) -> None:
    from .assertions import assert_readonly_result

    if ctx.dry_run:
        return
    selector = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
    canvas = ctx.page.frame_locator(selector).locator("canvas").first
    inspect = "async () => (await window.gridcraft.uiInspect()).editor"

    def compare():
        actual = canvas.evaluate(inspect, timeout=8000)
        if actual is None or any(actual.get(key) != value for key, value in args.items()):
            raise StepError(f"GridCraft expected active cell editor {args!r}, observed {actual!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("assert_deckcraft_file_view")
def deckcraft_file_view(ctx: StepContext, args: Any) -> None:
    from .assertions import assert_readonly_result

    if type(args) is not bool:
        raise StepError("assert_deckcraft_file_view: expected a boolean")
    if ctx.dry_run:
        return
    selector = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
    canvas = ctx.page.frame_locator(selector).locator("canvas").first
    inspect = "async (_, open) => Boolean((await window.deckcraft.uiInspect()).backstage) === open"
    assert_readonly_result({"timeout_sec": 12}, lambda: canvas.evaluate(inspect, args, timeout=8000))


@verb("assert_deckcraft_slide")
def deckcraft_slide(ctx: StepContext, args: Any) -> None:
    from .assertions import assert_readonly_result

    if ctx.dry_run:
        return
    selector = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'
    canvas = ctx.page.frame_locator(selector).locator("canvas").first
    inspect = """async (_, expected) => {
        const api = window.deckcraft;
        const doc = await api.docInspect();
        const selected = doc.selection.slide;
        const slide = doc.slides[selected];
        const actual = {
            count: doc.slides.length,
            selected: selected + 1,
            layout: slide?.layout,
            notes: slide?.notes,
            editing: doc.selection.text != null,
        };
        if ("palette" in expected) {
            const ui = await api.uiInspect();
            actual.palette = Boolean(ui.palette);
        }
        if (expected.texts) {
            const current = await api.execute("slide.inspect", {index: selected});
            actual.texts = current.shapes.map(shape => shape.text).filter(Boolean);
        }
        return actual;
    }"""

    def compare():
        actual = canvas.evaluate(inspect, args, timeout=8000)
        for key, expected in args.items():
            value = actual.get(key)
            matches = all(item in (value or []) for item in expected) if key == "texts" else value == expected
            if not matches:
                raise StepError(f"DeckCraft {key}: expected {expected!r}, observed {value!r}")
        return True

    assert_readonly_result({"timeout_sec": 12}, compare)


@verb("replace_preview_file_fixture")
def replace_preview_file_fixture(ctx: StepContext, args: Any) -> None:
    if not isinstance(args, dict) or set(args) != {"file", "copy_from"}:
        raise StepError("replace_preview_file_fixture: expected {file, copy_from}")
    if ctx.dry_run:
        return
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    if manifest.get("mode") != "browser" or not all(name in manifest["files"] for name in args.values()):
        raise StepError("replace_preview_file_fixture: both files must be seeded in the browser fixture")
    root = manifest["root"]
    ctx.page.evaluate("""async ({target, source}) => {
      const { vfsReadBytes, vfsWriteBytes } = await import('/src/stubs/localVfs.ts');
      await vfsWriteBytes(target, await vfsReadBytes(source));
    }""", {"target": root + "/" + args["file"], "source": root + "/" + args["copy_from"]})


@verb("media_playback_trace")
def media_trace(ctx: StepContext, args: Any) -> None:
    from ..media_playback_observation import browser
    browser(ctx, args)


@verb("assert_download")
def assert_download(ctx: StepContext, args: Any) -> None:
    from pathlib import Path
    import hashlib
    from .keyboard import step_press
    allowed = {"trigger", "trigger_position", "key", "macos_key", "delay_ms", "filename", "contains", "artifact", "office"}
    has_trigger = isinstance(args, dict) and bool(args.get("trigger"))
    has_key = isinstance(args, dict) and bool(args.get("key"))
    if not isinstance(args, dict) or set(args) - allowed or has_trigger == has_key or not args.get("filename"):
        raise StepError("assert_download: expected filename, one of trigger or key, and optional contains, artifact or office checks")
    trigger_position = args.get("trigger_position") if isinstance(args, dict) else None
    if trigger_position is not None and (
        not has_trigger
        or not isinstance(trigger_position, dict)
        or set(trigger_position) != {"x", "y"}
        or any(type(value) is not int or value < 0 for value in trigger_position.values())
    ):
        raise StepError("assert_download: trigger_position expects integer x and y offsets and requires trigger")
    office = args.get("office")
    office_checks = {"xml", "attributes", "slide_count", "slides", "shared_string_cells"}
    if office is not None and (not isinstance(office, dict) or not office or set(office) - office_checks):
        raise StepError("assert_download: office expects XML, attribute, cell or slide checks on the downloaded package")
    if ctx.dry_run:
        return
    record = {"mode": "browser", "trigger": args.get("trigger") or args.get("key"), "passed": False}
    try:
        with ctx.page.expect_download(timeout=90000) as pending:
            if has_trigger:
                if trigger_position is not None:
                    ctx.page.locator(args["trigger"]).click(position=trigger_position)
                else:
                    ctx.page.locator(args["trigger"]).click()
            else:
                press_args: dict[str, Any] = {"key": args["key"]}
                if "macos_key" in args:
                    press_args["macos_key"] = args["macos_key"]
                if "delay_ms" in args:
                    press_args["delay_ms"] = args["delay_ms"]
                step_press(ctx, press_args)
        download = pending.value
        if download.suggested_filename != args["filename"]:
            raise StepError("assert_download: suggested filename differs")
        if download.failure():
            raise StepError("assert_download: " + str(download.failure()))
        target = ctx.case_dir / ("download-" + str(ctx.step_index) + "-" + Path(download.suggested_filename).name)
        download.save_as(target)
        data = target.read_bytes()
        if not data or any(text.encode("utf-8") not in data for text in args.get("contains", [])):
            raise StepError("assert_download: empty download or missing required bytes")
        if args.get("artifact"):
            from ..export_quality import inspect_quality
            record["quality"] = inspect_quality(target, args["artifact"])
        if office:
            from ..office_package import check_package
            record["office"] = check_package(target, target, office)
        record.update(passed=True, path=str(target), size=len(data), sha256=hashlib.sha256(data).hexdigest())
        if target.name.endswith((".taomni-sessions.json", ".csv")):
            ctx.case_state.setdefault("session_exports", {})[ctx.step_index] = (
                target, download.suggested_filename, record["sha256"],
            )
    finally:
        with (ctx.case_dir / "file-open-downloads.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(record) + "\n")


@verb("viewer_raster")
def raster(ctx: StepContext, args: Any) -> None:
    from ..viewer_raster import browser
    browser(ctx, args)


@verb("pdfcraft_insert_page")
def pdfcraft_insert_page(ctx: StepContext, args: Any) -> None:
    from ..office_frame_input import PDF_INSERT_PAGE_MENU, PDF_LAST_PAGE_KEY, PDF_LAST_PAGE_MACOS_KEY, assert_pdf_insert_target
    from .assertions import assert_readonly_result
    from .keyboard import step_press
    from .pdfcraft import assert_state
    if args is not None:
        raise StepError("No parameters expected for the PDF edit")
    if ctx.dry_run:
        return
    selector = '[data-testid="taoffice-craft"]:not([inert]) iframe[title="PdfCraft"]:visible'
    frame = ctx.page.locator(selector)
    frame.click()
    step_press(ctx, {"key": "Mod+k", "delay_ms": 60})
    assert_state(ctx, {"palette_open": True})
    ctx.page.keyboard.type("Fit one full page", delay=20)
    step_press(ctx, "Enter")
    assert_state(ctx, {"palette_open": False})
    step_press(ctx, {"key": PDF_LAST_PAGE_KEY, "macos_key": PDF_LAST_PAGE_MACOS_KEY, "delay_ms": 60})
    canvas = ctx.page.frame_locator(selector).locator("canvas").first
    assert_readonly_result({"timeout_sec": 12}, lambda: assert_pdf_insert_target(
        canvas.evaluate("() => window.pdfcraft.docInspect()", timeout=8000)))
    for _, x, y, hover in PDF_INSERT_PAGE_MENU:
        action = frame.hover if hover else frame.click
        action(position={"x": x, "y": y})
        ctx.page.wait_for_timeout(350)


@verb("fail_next_craft_runtime")
def fail_next_craft_runtime(ctx: StepContext, args: Any) -> None:
    if args is not None:
        raise StepError("fail_next_craft_runtime: no parameters expected")
    if not ctx.dry_run:
        ctx.page.route("**/craft-editor.wasm", lambda route: route.fulfill(body=b""), times=1)


@verb("assert_illustrated_picture")
def illustrated_picture(ctx: StepContext, args: Any) -> None:
    from ..illustrated_picture import browser
    browser(ctx, args)


@verb("assert_ppt_list_preview")
def ppt_list_preview(ctx: StepContext, args: Any) -> None:
    from ..ppt_list_preview import browser
    browser(ctx, args)


@verb("assert_drawio_preview")
def drawio_preview(ctx: StepContext, args: Any) -> None:
    from ..drawio_roundtrip import assert_preview
    assert_preview(ctx, args)


@verb("assert_drawio_roundtrip")
def drawio_roundtrip(ctx: StepContext, args: Any) -> None:
    from ..drawio_roundtrip import assert_export
    assert_export(ctx, args)


@verb("control_wheel")
def control_wheel(ctx: StepContext, args: Any) -> None:
    from ..control_wheel import browser
    browser(ctx, args)


@verb("show_explorer_preview")
def show_preview(ctx: StepContext, args: Any) -> None:
    from ..explorer_preview_visibility import browser
    browser(ctx, args)


@verb("terminal_file_link")
def terminal_link(ctx: StepContext, args: Any) -> None:
    from ..terminal_file_link import browser
    browser(ctx, args)


@verb("html_preview_click")
def html_click(ctx: StepContext, args: Any) -> None:
    from ..html_preview_observation import browser_click
    browser_click(ctx, args)


@verb("assert_html_network")
def html_network(ctx: StepContext, args: Any) -> None:
    from ..html_preview_observation import browser_observe
    browser_observe(ctx, args)


@verb("reveal_project_tree_row")
def reveal_tree(ctx: StepContext, args: Any) -> None:
    from ..project_tree_reveal import run, validate
    validate(args)
    if not ctx.dry_run:
        run(ctx, args)

@verb("click_in_frame")
def click_in_frame(ctx: StepContext, args: Any) -> None:
    """One trusted pointer click inside a same-page cross-origin frame.

    Browser mode uses Playwright's frame locator. Native uses pointer dispatch
    at the fixture-known frame-relative `point` because the opaque-origin
    document is not readable from the host WebView.
    """
    if not isinstance(args, dict) or not isinstance(args.get("frame"), str) or not isinstance(args.get("selector"), str):
        raise StepError("click_in_frame: expected {frame, selector, point?}")
    if ctx.dry_run:
        return
    ctx.page.frame_locator(args["frame"]).locator(args["selector"]).first.click()


@verb("choose_session_export")
def choose_session_export(ctx: StepContext, args: Any) -> None:
    """Answer a session import picker with bytes verified earlier in this case."""
    import hashlib

    if not isinstance(args, dict) or set(args) != {"trigger", "step"}:
        raise StepError("choose_session_export expects {trigger, step}")
    step = args["step"]
    if type(step) is not int or step < 1 or not isinstance(args["trigger"], str) or not args["trigger"].strip():
        raise StepError("choose_session_export requires a selector and positive download step")
    if ctx.dry_run:
        return
    entry = ctx.case_state.get("session_exports", {}).get(step)
    if not entry or step >= ctx.step_index:
        raise StepError("choose_session_export requires an earlier successful session export")
    target, name, digest = entry
    if target.parent != ctx.case_dir or target.is_symlink() or not target.is_file():
        raise StepError("choose_session_export requires a regular file from this case")
    data = target.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise StepError("choose_session_export download changed after verification")
    mime = "text/csv" if name.endswith(".csv") else "application/json"
    with ctx.page.expect_file_chooser(timeout=15000) as chooser:
        ctx.page.locator(args["trigger"]).click()
    chooser.value.set_files({"name": name, "mimeType": mime, "buffer": data})
