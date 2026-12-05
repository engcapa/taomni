"""Read visible text painted by the signed Craft editor."""
import json
import subprocess
import time

from PIL import Image

from .craft_menu_input import SELECTOR
from .steps import StepError


def verify(ctx, args):
    if not isinstance(args, dict) or set(args) - {"contains", "name", "language"}:
        raise StepError("assert_craft_canvas_text expects contains, name and optional language")
    expected, name = args.get("contains"), args.get("name")
    language = args.get("language", "eng")
    if not expected or not isinstance(expected, str) or not isinstance(name, str) or not name.replace("-", "").isalnum():
        raise StepError("Expected sample text and a simple artifact name")
    if language not in {"eng", "chi_sim"}:
        raise StepError("Unknown Craft OCR language")
    if getattr(ctx, "dry_run", False):
        return "dry-run Craft text observation"

    session = ctx.session
    bounds = session.execute(f"""
        const frame = document.querySelector({json.dumps(SELECTOR)});
        const box = frame?.getBoundingClientRect();
        return box ? {{left: box.left, top: box.top, right: box.right, bottom: box.bottom,
            width: innerWidth, height: innerHeight}} : null;
        """)
    if not bounds:
        raise StepError("Expected a visible Craft frame")
    path = ctx.case_dir / f"{name}.png"
    for attempt in range(3):
        session.screenshot(path)
        with Image.open(path) as image:
            sx, sy = image.width / bounds["width"], image.height / bounds["height"]
            region = image.crop(tuple(round(bounds[key] * factor) for key, factor in
                (("left", sx), ("top", sy), ("right", sx), ("bottom", sy))))
            crop = path.with_suffix(".crop.png")
            region.resize((region.width * 2, region.height * 2), Image.Resampling.LANCZOS).save(crop)
        text = subprocess.check_output(
            ["tesseract", str(crop), "stdout", "-l", language, "--psm", "11"],
            encoding="utf-8", timeout=15,
        )
        path.with_suffix(".txt").write_text(text, encoding="utf-8")
        if "".join(expected.split()).casefold() in "".join(text.split()).casefold():
            return f"Read {expected!r} on the installed editor canvas"
        if attempt < 2:
            time.sleep(0.25)
    raise StepError(f"Did not read {expected!r} on the installed editor canvas: {text.strip()}")
