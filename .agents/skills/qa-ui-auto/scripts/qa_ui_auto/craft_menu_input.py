"""Operate the installed Canvas ribbon through the native WebView pointer."""

from pathlib import Path
import json
import platform
import time

from .office_frame_input import frame
from .steps import StepError

SELECTOR = '[data-testid="taoffice-craft"] iframe'


def ribbon_menu(ctx, app):
    if app not in ("wordcraft", "gridcraft", "deckcraft"):
        raise StepError("Expected a Craft ribbon editor")
    if getattr(ctx, "dry_run", False):
        return "dry-run ribbon menu"
    if platform.system() == "Darwin":
        from . import office_macos
        return office_macos.ribbon_menu(ctx, app)
    from native_pointer import click_viewport_point
    session = ctx.session
    rect = session.execute(f"return document.querySelector('{SELECTOR}').getBoundingClientRect().toJSON()")

    def inspect():
        with frame(session, SELECTOR):
            session.execute(f"""window.__qaRibbon = null;
                window.{app}.uiInspect().then(info => window.__qaRibbon = {{
                    window: info.window, backstage: info.backstage || info.ui.backstage || false,
                    tab: info.ui.tab || info.ui.ribbonTab || info.ui.ribbon_tab
                }}, error => window.__qaRibbon = {{error:String(error)}}); return true;""")
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                value = session.execute("return window.__qaRibbon")
                if value:
                    return value
                time.sleep(0.08)
            raise StepError("The installed editor did not expose its active ribbon state")

    if session.execute(f"return document.querySelector('{SELECTOR}').getAttribute('sandbox')") != "allow-scripts":
        raise StepError("Expected the isolated signed Craft frame")
    before = inspect()
    scale = rect["width"] / before["window"][0]

    def click(x, y):
        click_viewport_point(session, round(rect["left"] + x * scale), round(rect["top"] + y * scale))
        time.sleep(0.25)

    # Fixed UI points are relative to the editor, scaled with its observed viewport.
    # File is the first entry in the first control in the title strip.
    click(20, 18)
    session.screenshot(Path(ctx.case_dir) / (app + "-menu.png"))
    click(32, 45)
    opened = inspect()
    if not opened["backstage"]:
        raise StepError(f"The first toolbar's menu did not open File: {before}, {opened}")
    session.press_combo("Escape")
    time.sleep(0.25)
    closed = inspect()
    if closed["backstage"]:
        raise StepError("Escape did not return to the document from File")
    (Path(ctx.case_dir) / (app + "-menu.json")).write_text(json.dumps(
        dict(before=before, file=opened, document=closed, scale=scale), indent=2))
    return "Opened File through the compact toolbar menu and returned to the document"


def edit(ctx, app):
    second = app.endswith("-second")
    app = app.removesuffix("-second")
    if app not in ("wordcraft", "gridcraft", "deckcraft"):
        raise StepError("Expected a Craft ribbon editor")
    if getattr(ctx, "dry_run", False):
        return "dry-run Office input"
    if platform.system() == "Darwin":
        from . import office_macos
        return office_macos.edit(ctx, app, second)
    if app == "deckcraft":
        from .native_click import native_click
        return native_click(ctx, {"selector": SELECTOR, "position": {"x": 258, "y": 64}})
    from .native_steps import _do_native_keys
    marker = "z" if second else "q"
    keys = (["End", "Enter", marker] if second else ["End", marker]) if app == "wordcraft" else [marker, "Enter"]
    options = {"selector": SELECTOR, "keys": keys}
    if platform.system() == "Windows":
        options["transport"] = "webdriver"
    return _do_native_keys(ctx, options)


def save(ctx, action):
    """Use the quick-access button or OS shortcuts in the focused editor."""
    locations = {"wordcraft": 141, "gridcraft": 179, "deckcraft": 74}
    if action not in {*locations, "shortcut", "copy"}:
        raise StepError("Unknown Office save action")
    if getattr(ctx, "dry_run", False):
        return "dry-run Office save"
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        window = OfficeWindow(ctx, SELECTOR)
        if action == "copy" and window.box["title"] == "PdfCraft":
            # Focus the PDF canvas within the foreign-origin WKWebView frame.
            window.input(window.box["w"] / 2, window.box["h"] / 2)
        window.input(locations.get(action, 32), 18, "click" if action in locations else action)
    elif action in locations:
        from .native_click import native_click
        native_click(ctx, {"selector": SELECTOR, "position": {"x": locations[action], "y": 18}})
    else:
        from .native_steps import _do_native_keys
        options = {"selector": SELECTOR, "keys": ["Control+Shift+s" if action == "copy" else "Control+s"]}
        if platform.system() == "Windows":
            options["transport"] = "webdriver"
        _do_native_keys(ctx, options)
    return "Activated the Office save command"


def open_document(ctx, app):
    if app not in {"wordcraft", "gridcraft", "deckcraft", "pdfcraft"}:
        raise StepError("Expected a Craft editor")
    if getattr(ctx, "dry_run", False):
        return "dry-run Office open command"
    selector = SELECTOR if app == "pdfcraft" else '.file-workspace-pane:not([hidden]) ' + SELECTOR
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        window = OfficeWindow(ctx, selector)
        window.input(window.box["w"] / 2, window.box["h"] / 2)
        window.input(window.box["w"] / 2, window.box["h"] / 2, "open-document")
    else:
        from .native_steps import _do_native_keys
        ctx.session.click(selector)
        options = {"selector": selector, "keys": ["Control+o"]}
        if platform.system() == "Windows":
            options["transport"] = "webdriver"
        _do_native_keys(ctx, options)
    return "Requested a file from the focused Office document"
