"""Exercise the installed editor's ribbon disclosure and inspect the editing surface."""
from pathlib import Path
import json
import platform
import re
import subprocess
import time

from .office_frame_input import frame
from .steps import StepError

SELECTOR = '[data-testid="taoffice-craft"] iframe'


def verify(ctx, app):
    if app not in {"wordcraft", "gridcraft", "deckcraft"}:
        raise StepError("Expected an Office ribbon editor")
    if getattr(ctx, "dry_run", False):
        return "dry-run ribbon collapse and expand"
    session = ctx.session
    box = session.execute(f"""const r=document.querySelector('{SELECTOR}').getBoundingClientRect();
        return {{x:r.x,y:r.y,w:r.width,h:r.height,vw:innerWidth,vh:innerHeight}}""")
    # The presentation editor places the disclosure beside its menu. The Word
    # and sheet editors place it at the trailing edge of the ribbon.
    x = 48 if app == "deckcraft" else box["w"] - 22
    y = 51
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        owner = OfficeWindow(ctx, SELECTOR)
        activate = lambda: owner.input(x, y)
    else:
        from native_pointer import click_viewport_point
        activate = lambda: click_viewport_point(session, round(box["x"] + x), round(box["y"] + y))

    def observe(stage):
        png = Path(ctx.case_dir) / f"{app}-ribbon-{stage}.png"
        session.screenshot(png)
        if platform.system() == "Darwin":
            # WKWebView renders the foreign-origin frame outside the QA bridge.
            # Read visible commands from its toolbar, isolated from document text.
            from PIL import Image
            with Image.open(png) as image:
                sx, sy = image.width / box["vw"], image.height / box["vh"]
                area = ((box["x"]+80)*sx, (box["y"]+45)*sy,
                        (box["x"]+box["w"]-35)*sx, (box["y"]+126)*sy)
                strip = image.crop(tuple(round(n) for n in area))
                strip.resize((strip.width*2, strip.height*2)).save(png.with_suffix(".strip.png"))
            text = subprocess.check_output(["tesseract", str(png.with_suffix(".strip.png")), "stdout", "-l", "eng",
                                            "--psm", "11"], text=True, encoding="utf-8", timeout=15)
            return {"labels": sorted(set(re.findall(r"[A-Za-z]{4,}", text.casefold())))}
        with frame(session, SELECTOR):
            session.execute(f"""window.__qaRibbonLayout=null;
                window.{app}.uiInspect().then(s=>window.__qaRibbonLayout={{
                    collapsed:s.ui.ribbonCollapsed ?? s.ui.ribbon_collapsed,
                    surface:s.canvasRect || s.grid}},e=>window.__qaRibbonLayout={{error:String(e)}});return true;""")
            deadline = time.monotonic()+5
            while time.monotonic() < deadline:
                state = session.execute("return window.__qaRibbonLayout")
                if state:
                    return state
                time.sleep(0.1)
        raise StepError("No ribbon layout from the installed canvas")

    states = [observe("expanded")]
    for stage in ("collapsed", "restored"):
        activate()
        time.sleep(0.5)
        measured = observe(stage)
        # The disclosure can change before the next measured layout frame.
        if stage == "restored" and measured.get("surface"):
            deadline = time.monotonic() + 5
            while abs(measured["surface"][3] - states[0]["surface"][3]) > 2 and time.monotonic() < deadline:
                time.sleep(0.15)
                measured = observe(stage)
        states.append(measured)
    before, small, restored = states
    (Path(ctx.case_dir) / f"{app}-ribbon-layout.json").write_text(json.dumps(states, indent=2))
    if "labels" in before:
        hidden = set(before["labels"]).intersection(restored["labels"]).difference(small["labels"])
        if len(hidden) < 2:
            raise StepError(f"Expected two restored ribbon commands, observed {states}")
    elif (any(not s.get("surface") for s in states) or small["collapsed"] is not True
          or before["collapsed"] or restored["collapsed"]
          or small["surface"][3] < before["surface"][3]+20
          or abs(restored["surface"][3]-before["surface"][3]) > 2):
        raise StepError(f"Ribbon disclosure did not make room for the document and restore it: {states}")
    return "Collapsed and restored the ribbon in the active editor"
