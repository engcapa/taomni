"""Drive opaque Office canvases in WKWebView using the owned OS window and visible labels."""
import json
import os
from pathlib import Path
import subprocess
import time

from .steps import StepError

HERE = Path(__file__).parent
CRAFT = '[data-testid="taoffice-craft"] iframe'
DIAGRAM = '[data-testid="taoffice-drawio-editor"] iframe'


class OfficeWindow:
    def __init__(self, ctx, selector):
        self.ctx = ctx
        self.session = ctx.session
        self.box = self.session.execute(f"""
            const visible = Array.from(document.querySelectorAll({json.dumps(selector)}))
                .map(frame => ({{frame, rect: frame.getBoundingClientRect()}}))
                .filter(({{frame, rect}}) => rect.width > 0 && rect.height > 0
                    && getComputedStyle(frame).visibility === 'visible');
            if (visible.length !== 1) return null;
            const [{{frame, rect}}] = visible;
            if (frame.getAttribute('sandbox') !== 'allow-scripts') throw Error('Unexpected sandbox');
            return {{x: rect.x, y: rect.y, w: rect.width, h: rect.height,
                vw: innerWidth, vh: innerHeight, title: frame.title}};
        """)
        if self.box is None:
            raise StepError("Expected exactly one visible Office frame for macOS input")

    def input(self, x, y, action="click", *, chords=()):
        box = self.box
        env = dict(os.environ, QA_HTML_APPLICATION=str(Path(self.session.application).resolve()),
                   QA_HTML_CLIENT_X=str(box["x"] + x), QA_HTML_CLIENT_Y=str(box["y"] + y),
                   QA_HTML_CLIENT_WIDTH=str(box["vw"]), QA_HTML_CLIENT_HEIGHT=str(box["vh"]),
                   QA_WEBVIEW_POINTER_ACTION=action, QA_WEBVIEW_KEYS=json.dumps(chords))
        try:
            subprocess.run(["osascript", "-l", "JavaScript", str(HERE / "html_preview_macos.js")],
                           env=env, check=True, capture_output=True, text=True, timeout=30)
        except subprocess.CalledProcessError as error:
            raise StepError(f"macOS Office input failed: {error.stderr.strip()}") from error
        time.sleep(0.3)

    def label(self, stage, wanted, region=None):
        screenshot = Path(self.ctx.case_dir) / (stage + ".png")
        self.session.screenshot(screenshot)
        result = subprocess.run(["swift", str(HERE / "office_text_macos.swift"), str(screenshot)],
                                check=True, capture_output=True, text=True, timeout=60)
        boxes = json.loads(result.stdout)
        expected = wanted.lower().strip(".…")
        matches = []
        for item in boxes:
            label = item["label"].strip().lower().strip(".…").strip()
            x = item["x"] * self.box["vw"] - self.box["x"]
            y = item["y"] * self.box["vh"] - self.box["y"]
            if (label == expected and 0 <= x < self.box["w"] and 0 <= y < self.box["h"]
                    and (not region or region(x, y))):
                matches.append((x, y))
        if len(matches) != 1:
            raise StepError(f"{stage}: expected one visible {wanted!r}, got {matches}; labels={boxes}")
        return matches[0]


def ribbon_menu(ctx, app):
    window = OfficeWindow(ctx, CRAFT)
    window.input(20, 18)
    point = window.label(app + "-menu", "File", lambda x, y: x < 160 and y < 140)
    window.input(*point)
    # The backstage page offers New/Open. A click outside the menu cannot pass this check.
    window.label(app + "-file", "Open", lambda x, y: x < 200)
    window.input(*point, "escape")
    return "Opened File on the installed canvas and returned using the system Escape key"


def edit(ctx, app, second=False):
    window = OfficeWindow(ctx, CRAFT)
    if app == "deckcraft":
        # After expanding the ribbon, WKWebView may still hover the disclosure
        # button. Move onto New Slide before posting the single edit click.
        window.input(196, 96, "hover")
        window.input(196, 96)
    else:
        window.input(window.box["w"]/2, window.box["h"]/2, ("word-text" if app == "wordcraft" else "sheet-text") + ("-second" if second else ""))
    return "Edited the focused Office document using the OS input stream"


def _pdf_submenu(window, parent, stage, label):
    # The WebView can coalesce the first mouse move after opening the menu.
    # Move within the same parent row and require its visible child to the right.
    x, y = parent
    for attempt, dx in enumerate((0, 4, -4)):
        window.input(x + dx, y, "hover")
        try:
            return window.label(f"pdfcraft-{stage}-{attempt}", label,
                                lambda px, py: px > x and py > 42)
        except StepError:
            if attempt == 2:
                raise


def insert_page(ctx):
    from . import craft_canvas_input
    from .office_frame_input import PDF_LAST_PAGE_MACOS_KEY
    window = OfficeWindow(ctx, CRAFT)
    window.input(window.box["w"] / 2, window.box["h"] / 2)
    window.input(1, 1, "keys", chords=["Meta+k"])
    craft_canvas_input.paste(ctx, "Fit one full page")
    time.sleep(0.15)
    window.input(1, 1, "keys", chords=["Enter"])
    window.input(1, 1, "keys", chords=[PDF_LAST_PAGE_MACOS_KEY])
    window.input(25, 29)
    edit = window.label("pdfcraft-edit", "Edit", lambda x, y: y > 42)
    pages = _pdf_submenu(window, edit, "pages", "Pages")
    insert = _pdf_submenu(window, pages, "insert", "Insert blank page")
    window.input(*insert, "hover")
    window.input(*insert)
    return "Switched to single-page fit, navigated to the last page and chose Insert blank page from Edit → Pages"


def diagram_geometry(ctx):
    window = OfficeWindow(ctx, DIAGRAM)
    window.input(22, 18)
    file = window.label("drawio-main", "File", lambda x, y: x < 160)
    if file[1] > 85:
        raise StepError(f"File menu is not below the toolbar: {file}")
    window.input(*file, "hover")
    save = window.label("drawio-file", "Save", lambda x, y: x > file[0])
    if save[0] <= file[0] + 28:
        raise StepError(f"File submenu overlaps its parent: {file}, {save}")
    window.input(window.box["w"]/2, window.box["h"]-55)
    before = window.label("drawio-canvas", "Routing intake")
    window.input(*before, "double")
    after = window.label("drawio-editing", "Routing intake")
    if max(abs(a-b) for a,b in zip(before, after)) > 3:
        raise StepError(f"Double-click moved the visible label: {before}, {after}")
    window.input(*after, "replace-label")
    return "Opened File and edited the shape label in place with the OS pointer"
