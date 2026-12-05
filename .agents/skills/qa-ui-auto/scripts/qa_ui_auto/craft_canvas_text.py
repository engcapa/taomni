"""Read visible text painted by the signed Craft editor."""
import json
import subprocess
import time

from PIL import Image

from .craft_menu_input import SELECTOR
from .steps import StepError


def verify(ctx, args):
    if not isinstance(args, dict) or set(args) - {"contains", "name", "language", "region"}:
        raise StepError("assert_craft_canvas_text expects contains, name and optional language and region")
    expected, name = args.get("contains"), args.get("name")
    language = args.get("language", "eng")
    region = args.get("region")
    if not expected or not isinstance(expected, str) or not isinstance(name, str) or not name.replace("-", "").isalnum():
        raise StepError("Expected sample text and a simple artifact name")
    if language not in {"eng", "chi_sim"}:
        raise StepError("Unknown Craft OCR language")
    if region is not None and (not isinstance(region, dict) or set(region) != {"x", "y", "width", "height"}
            or any(type(value) is not int for value in region.values())
            or region["width"] <= 0 or region["height"] <= 0):
        raise StepError("Craft OCR region expects integer x, y, width and height with a positive size")
    if getattr(ctx, "dry_run", False):
        return "dry-run Craft text observation"

    session = ctx.session
    bounds = session.execute(f"""
        const frame = [...document.querySelectorAll({json.dumps(SELECTOR)})]
            .find(el => el.getClientRects().length > 0);
        const box = frame?.getBoundingClientRect();
        return box ? {{left: box.left, top: box.top, right: box.right, bottom: box.bottom,
            width: innerWidth, height: innerHeight}} : null;
        """)
    if not bounds:
        raise StepError("Expected a visible Craft frame")
    left, top, right, bottom = (bounds[key] for key in ("left", "top", "right", "bottom"))
    if region is not None:
        x = (right if region["x"] < 0 else left) + region["x"]
        y = (bottom if region["y"] < 0 else top) + region["y"]
        if not (left <= x and top <= y and x + region["width"] <= right and y + region["height"] <= bottom):
            raise StepError("Craft OCR region must fit inside the visible frame")
        left, top, right, bottom = x, y, x + region["width"], y + region["height"]
    path = ctx.case_dir / f"{name}.png"
    for attempt in range(3):
        session.screenshot(path)
        with Image.open(path) as image:
            sx, sy = image.width / bounds["width"], image.height / bounds["height"]
            sample = image.crop((round(left * sx), round(top * sy), round(right * sx), round(bottom * sy)))
            if region is not None:
                sample = sample.convert("L")
            crop = path.with_suffix(".crop.png")
            sample.resize((sample.width * 2, sample.height * 2), Image.Resampling.LANCZOS).save(crop)
        text = subprocess.check_output(
            ["tesseract", str(crop), "stdout", "-l", language, "--psm", "6" if region is not None else "11"],
            encoding="utf-8", timeout=15,
        )
        path.with_suffix(".txt").write_text(text, encoding="utf-8")
        if "".join(expected.split()).casefold() in "".join(text.split()).casefold():
            return f"Read {expected!r} on the installed editor canvas"
        if attempt < 2:
            time.sleep(0.25)
    raise StepError(f"Did not read {expected!r} on the installed editor canvas: {text.strip()}")
