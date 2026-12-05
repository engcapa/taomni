"""Read the signed editor's menu text from the native window after a language change."""
from pathlib import Path
import platform
import re
import subprocess
import time

from PIL import Image

from .steps import StepError


SELECTOR = '[data-testid="taoffice-craft"] iframe'


def menu_language(ctx, options):
    app, language = options["editor"], options["language"]
    if app not in {"wordcraft", "gridcraft", "deckcraft", "pdfcraft"} or language not in {"en", "zh-CN"}:
        raise StepError("Expected a Craft editor and an English or Chinese menu")
    if getattr(ctx, "dry_run", False):
        return "dry-run embedded menu language"
    session = ctx.session
    rect = session.execute(f"""const r=document.querySelector('{SELECTOR}').getBoundingClientRect();
        return {{x:r.left,y:r.top,width:r.width,height:r.height,vw:innerWidth,vh:innerHeight}}""")
    x, y = (25, 29) if app == "pdfcraft" else (20, 18)
    if platform.system() == "Darwin":
        from .office_macos import OfficeWindow
        owner = OfficeWindow(ctx, SELECTOR)
        owner.input(x, y)
    else:
        from native_pointer import click_viewport_point
        click_viewport_point(session, round(rect["x"] + x), round(rect["y"] + y))
    try:
        time.sleep(0.35)
        png = Path(ctx.case_dir) / f"{app}-{language}-menu.png"
        session.screenshot(png)
        with Image.open(png) as image:
            sx, sy = image.width / rect["vw"], image.height / rect["vh"]
            left, top = rect["x"], rect["y"] + y + 9
            region = image.crop(tuple(round(n) for n in
                (left * sx, top * sy, (left + min(rect["width"], 168)) * sx,
                 (top + min(rect["height"] - y - 9, 250)) * sy)))
            region.resize((region.width * 3, region.height * 3), Image.Resampling.LANCZOS).save(png.with_suffix(".crop.png"))
        lang = "chi_sim" if language == "zh-CN" else "eng"
        text = subprocess.check_output(["tesseract", str(png.with_suffix(".crop.png")), "stdout",
                                       "-l", lang, "--psm", "6"], text=True, encoding="utf-8", timeout=15)
        png.with_suffix(".txt").write_text(text, encoding="utf-8")
        labels = ("文件", "编辑", "视图", "插入", "开始", "帮助", "绘图", "设计", "审阅") if lang == "chi_sim" else (
            "File", "Edit", "View", "Insert", "Home", "Help", "Draw", "Design", "Review")
        text = re.sub(r"\s+", "", text).casefold()
        matches = [label for label in labels if label.casefold() in text]
        if len(matches) < 2:
            raise StepError(f"{app} menu in {language}: expected two readable labels, got {matches}. OCR: {text}")
        return "Read menu labels " + ", ".join(matches)
    finally:
        if platform.system() == "Darwin":
            owner.input(x, y, "escape")
        else:
            session.press_combo("Escape")
