"""Exercise the installed editor's ribbon disclosure and inspect the editing surface."""
from pathlib import Path
import json
import platform
import re
import subprocess
import time

from .craft_menu_input import _visible_selector
from .office_frame_input import frame
from .steps import StepError


def verify(ctx, app):
    if app not in {"wordcraft", "gridcraft", "deckcraft"}:
        raise StepError("Expected an Office ribbon editor")
    if getattr(ctx, "dry_run", False):
        return "dry-run ribbon collapse and expand"
    session = ctx.session
    selector = _visible_selector(session)
    box = session.execute(f"""const r=document.querySelector('{selector}').getBoundingClientRect();
        return {{x:r.x,y:r.y,w:r.width,h:r.height,vw:innerWidth,vh:innerHeight}}""")
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        owner = OfficeWindow(ctx, selector)
        activate = owner.input
    else:
        from native_pointer import click_viewport_point
        activate = lambda x, y: click_viewport_point(session, round(box["x"] + x), round(box["y"] + y))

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
        with frame(session, selector):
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
    right = box["w"] - 22
    for stage, x, y in (("collapsed", right, 53 if app == "deckcraft" else 85), ("restored", right, 18)):
        activate(x, y)
        time.sleep(0.5)
        measured = observe(stage)
        # The disclosure can change before the next measured layout frame.
        if stage == "restored" and measured.get("surface"):
            deadline = time.monotonic() + 5
            while abs(measured["surface"][3] - states[0]["surface"][3]) > 2 and time.monotonic() < deadline:
                time.sleep(0.15)
                measured = observe(stage)
        measured["clicked"] = {"x": x, "y": y}
        states.append(measured)
    before, small, restored = states
    (Path(ctx.case_dir) / f"{app}-ribbon-layout.json").write_text(json.dumps(states, indent=2))
    if "labels" in before:
        hidden = set(before["labels"]).intersection(restored["labels"]).difference(small["labels"])
        if len(hidden) < 2:
            raise StepError(f"Expected two restored ribbon commands, observed {states}")
    elif (any(not s.get("surface") for s in states) or small["collapsed"] is not True
          or before["collapsed"] or restored["collapsed"]
          or small["surface"][1] > {"wordcraft": 70, "gridcraft": 100, "deckcraft": 50}[app]
          or small["surface"][3] < before["surface"][3]+70
          or abs(restored["surface"][3]-before["surface"][3]) > 2):
        raise StepError(f"Ribbon disclosure did not make room for the document and restore it: {states}")
    return "Collapsed from the right edge of the ribbon and expanded from the upper-right title strip"
