"""Measure controls in installed sandbox frames and operate the desktop WebView."""
from contextlib import contextmanager
import json
import platform
from pathlib import Path
import time

from .steps import StepError


@contextmanager
def frame(session, selector):
    element = session.find(selector)
    path = session.endpoint("/frame")
    session.request("POST", path, {"id": {"element-6066-11e4-a52e-4f735466cecf": element}})
    try:
        yield
    finally:
        session.request("POST", path, {"id": None})


PDF_INSERT_PAGE_MENU = [
    ("Menu", 25, 29, False), ("Edit", 39, 97, True),
    ("Pages", 317, 297, True), ("Insert blank page", 597, 323, False),
]
PDF_LAST_PAGE_KEY = "Control+Shift+ArrowDown"
PDF_LAST_PAGE_MACOS_KEY = "Meta+Shift+ArrowDown"


def assert_pdf_insert_target(state):
    active = state["active"]
    document = next(doc for doc in state["documents"] if doc["active"])
    targets = active["selected_pages"] or [active["page"]]
    if targets != [document["pages"]]:
        raise StepError(f"Expected the insert command to target the last page ({document['pages']}), observed {targets}")
    return True


def insert_pdf_page(ctx, args):
    if args is not None:
        raise StepError("No parameters expected for the PDF edit")
    if getattr(ctx, "dry_run", False):
        return "dry-run PDF edit"
    if platform.system() == "Darwin":
        from . import office_macos
        return office_macos.insert_page(ctx)
    from native_pointer import click_viewport_point
    session = ctx.session
    selector = '[data-testid="taoffice-craft"] iframe'
    viewport = session.execute(f"return document.querySelector('{selector}').getBoundingClientRect().toJSON()")

    def read(expression):
        with frame(session, selector):
            session.execute(f"""window.__qaPdf = null;
              ({expression}).then(result => window.__qaPdf = {{result}},
                err => window.__qaPdf = {{error: String(err)}}); return true;""")
            until = time.monotonic() + 12
            while time.monotonic() < until:
                value = session.execute("return window.__qaPdf")
                if value:
                    if "error" in value:
                        raise StepError(str(value))
                    return value["result"]
                time.sleep(0.05)
        raise StepError("No response from the installed PDF editor")

    state = read("window.pdfcraft.docInspect()")
    scale = viewport["width"] / state["window"]["width"]
    click_viewport_point(session, round(viewport["left"] + viewport["width"] / 2),
                         round(viewport["top"] + viewport["height"] / 2))
    session.execute(f"document.querySelector({json.dumps(selector)})?.focus()")
    session.activate_linux_window()
    from . import craft_canvas_input
    from .steps.assertions import assert_readonly_result
    session.press_combo("Control+k")
    assert_readonly_result({"timeout_sec": 8}, lambda: read("window.pdfcraft.docInspect()").get("palette_open") is True)
    session.execute(f"document.querySelector({json.dumps(selector)})?.focus()")
    craft_canvas_input.paste(ctx, "Fit one full page")
    time.sleep(0.15)
    session.press_combo("Enter")
    assert_readonly_result({"timeout_sec": 8}, lambda: read("window.pdfcraft.docInspect()").get("palette_open") is False)
    session.press_combo(PDF_LAST_PAGE_KEY)
    assert_readonly_result({"timeout_sec": 8},
                           lambda: assert_pdf_insert_target(read("window.pdfcraft.docInspect()")))
    # Points are in the signed editor's logical coordinate system. The pinned
    # Canvas menu is drawn by egui. Its web backend exposes no AccessKit tree.
    # The saved PDF's page order independently verifies the selected command.
    path = []
    for label, x, y, hover in PDF_INSERT_PAGE_MENU:
        px = round(viewport["left"] + x * scale)
        py = round(viewport["top"] + y * scale)
        if label == "Insert blank page":
            session.screenshot(Path(ctx.case_dir) / "pdfcraft-page-menu.png")
        if hover:
            from native_pointer import MOUSE_SOURCE
            session.request("POST", session.endpoint("/actions"), {"actions": [{
                "type": "pointer", "id": MOUSE_SOURCE, "parameters": {"pointerType": "mouse"},
                "actions": [{"type": "pointerMove", "origin": "viewport", "duration": 100, "x": px, "y": py}]}]})
        else:
            click_viewport_point(session, px, py)
        path.append(dict(label=label, x=px, y=py))
        time.sleep(0.5)
    (Path(ctx.case_dir) / "pdfcraft-menu.json").write_text(json.dumps(path, indent=2))
    return "Inserted a blank page after the last page using Edit → Pages"


def drawio_geometry(ctx, args):
    if args is not None:
        raise StepError("No parameters expected for the diagram edit")
    if getattr(ctx, "dry_run", False):
        return "dry-run diagram geometry"
    if platform.system() == "Darwin":
        from . import office_macos
        return office_macos.diagram_geometry(ctx)
    from native_pointer import click_viewport_point, MOUSE_SOURCE
    session = ctx.session
    selector = '[data-testid="taoffice-drawio-editor"] iframe'
    rect = session.execute(f"return document.querySelector('{selector}').getBoundingClientRect().toJSON()")
    coords = """const box = el => {const r=el.getBoundingClientRect();
      return {x:r.x,y:r.y,w:r.width,h:r.height};};
      const canvas=document.querySelector('.geDiagramContainer');
      const menu=document.querySelector('.geToolbarContainer > .taoffice-diagram-menu');
      const shape=canvas.querySelector('path[fill="#dae8fc"], rect[fill="#dae8fc"]');
    """
    def measure(expr):
        with frame(session, selector):
            return session.execute(coords + "return " + expr)
    def point(r):
        return (round(rect["left"] + r["x"] + r["w"] / 2),
                round(rect["top"] + r["y"] + r["h"] / 2))
    menu = measure("box(menu)")
    toolbar = measure("box(menu.closest('.geToolbarContainer'))")
    if toolbar["y"] > 2 or not 0 <= menu["x"] < 35 or menu["y"] > toolbar["h"]:
        raise StepError(f"Toolbar or opener misplaced: {toolbar}, {menu}")
    click_viewport_point(session, *point(menu))
    popup = measure("box(document.querySelector('div.mxPopupMenu'))")
    if abs(popup["x"] - menu["x"]) > 12 or abs(popup["y"] - menu["y"] - menu["h"]) > 12:
        raise StepError(f"Main menu misplaced: {menu} -> {popup}")
    file_item = measure("box([...document.querySelectorAll('div.mxPopupMenu tr')].find(r=>r.innerText.trim()==='File'))")
    click_viewport_point(session, *point(file_item))
    child = measure("box([...document.querySelectorAll('div.mxPopupMenu')].find(p=>p!==document.querySelector('div.mxPopupMenu') && p.innerText.includes('Save')))")
    if child["x"] < popup["x"] + popup["w"] - 12 or abs(child["y"] - file_item["y"]) > 16:
        raise StepError(f"File submenu misplaced: {file_item} -> {child}")
    session.screenshot(Path(ctx.case_dir) / "drawio-file-submenu.png")
    # Close the open menu using the diagram's blank margin. Sending Escape to
    # the outer WebView can leave a native popup covering the intended shape.
    blank = measure("box(canvas)")
    click_viewport_point(session, round(rect["left"] + blank["x"] + blank["w"] - 25),
                         round(rect["top"] + blank["y"] + blank["h"] - 30))
    snapshot = "({shape:box(shape),scroll:[canvas.scrollLeft,canvas.scrollTop]})"
    before = measure(snapshot)
    x, y = point(before["shape"])
    actions = [{"type": "pointerMove", "origin": "viewport", "duration": 0, "x": x, "y": y}]
    for _ in range(2):
        actions.extend([{"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0},
                        {"type": "pause", "duration": 40}])
    session.request("POST", session.endpoint("/actions"), {"actions": [
        {"type": "pointer", "id": MOUSE_SOURCE, "parameters": {"pointerType": "mouse"}, "actions": actions}]})
    time.sleep(0.25)
    after = measure(snapshot)
    editor = measure("box(document.querySelector('.mxCellEditor[contenteditable=true]'))")
    during_edit = measure("box(menu)")
    if not during_edit["w"] or abs(during_edit["y"] - menu["y"]) > 2:
        raise StepError(f"Main menu moved during text editing: {menu}, {during_edit}")
    shape = after["shape"]
    if (before["scroll"] != after["scroll"] or abs(shape["x"] - before["shape"]["x"]) > 2
            or abs(shape["y"] - before["shape"]["y"]) > 2
            or abs(editor["x"] + editor["w"]/2 - shape["x"] - shape["w"]/2) > shape["w"]/2
            or abs(editor["y"] + editor["h"]/2 - shape["y"] - shape["h"]/2) > shape["h"]/2):
        raise StepError(f"Editing moved the diagram or label: {before}, {after}, {editor}")
    session.press_combo("Control+a")
    session.press_combo("q")
    session.press_combo("F2")
    (Path(ctx.case_dir) / "drawio-geometry.json").write_text(json.dumps(
        dict(toolbar=toolbar, menu=menu, popup=popup, submenu=child, before=before, after=after, editor=editor), indent=2))
    return "Measured the File popup and edited the shape label in place"
