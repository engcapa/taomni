"""Measure controls in installed sandbox frames and operate the desktop WebView."""
from contextlib import contextmanager
import json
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


def insert_pdf_page(ctx, args):
    if args is not None:
        raise StepError("No parameters expected for the PDF edit")
    if getattr(ctx, "dry_run", False):
        return "dry-run PDF edit"
    session = ctx.session
    selector = '[data-testid="taoffice-craft"] iframe'
    session.click(selector)
    with frame(session, selector):
        session.execute("""window.__qaPdfEdit = null;
          window.pdfcraft.execute('page.insert_blank', {}).then(
            result => { window.__qaPdfEdit = {result}; },
            error => { window.__qaPdfEdit = {error:String(error)}; });
          return true;""")
        until = time.monotonic() + 20
        while time.monotonic() < until:
            result = session.execute("return window.__qaPdfEdit")
            if result is not None:
                if "error" in result:
                    raise StepError(str(result))
                break
            time.sleep(0.1)
        else:
            raise StepError("The active PdfCraft page did not complete Insert Blank Page")
    return "Invoked the installed PDF editor's Insert Blank Page command"


def drawio_geometry(ctx, args):
    if args is not None:
        raise StepError("No parameters expected for the diagram edit")
    if getattr(ctx, "dry_run", False):
        return "dry-run diagram geometry"
    from native_pointer import click_viewport_point, MOUSE_SOURCE
    session = ctx.session
    selector = '[data-testid="taoffice-drawio-editor"] iframe'
    rect = session.execute(f"return document.querySelector('{selector}').getBoundingClientRect().toJSON()")
    coords = """const box = el => {const r=el.getBoundingClientRect();
      return {x:r.x,y:r.y,w:r.width,h:r.height};};
      const canvas=document.querySelector('.geDiagramContainer');
      const menu=document.querySelector('.geToolbar .taoffice-diagram-menu');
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
