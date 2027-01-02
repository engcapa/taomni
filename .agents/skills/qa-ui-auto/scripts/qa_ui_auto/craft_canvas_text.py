"""Read visible text painted by the signed Craft editor."""
from collections import defaultdict
from csv import DictReader
import json
import re
import subprocess
import time

from PIL import Image, ImageOps

from .craft_menu_input import SELECTOR
from .steps import StepError


def _space_footer(sample: Image.Image) -> Image.Image:
    """Keep the glyphs intact while widening blank columns in a tiny footer."""
    bounds = ImageOps.invert(sample).getbbox()
    if not bounds:
        return sample
    ink = sample.crop(bounds)
    spaced = Image.new("L", (ink.width * 2, ink.height), 255)
    dest = 0
    for x in range(ink.width):
        column = ink.crop((x, 0, x + 1, ink.height))
        spaced.paste(column, (dest, 0))
        dest += 2 if column.getextrema()[0] >= 245 else 1
    return spaced.crop((0, 0, dest, ink.height))


def text_center(tsv, expected, *, occurrence="unique"):
    reader = DictReader(tsv.splitlines(), delimiter="\t")
    if not reader.fieldnames or "level" not in reader.fieldnames:
        raise StepError("Tesseract did not return TSV output with a level column")
    lines = defaultdict(list)
    for row in reader:
        if row.get("level") == "5" and (row.get("text") or "").strip():
            key = (row["block_num"], row["par_num"], row["line_num"])
            lines[key].append(row)
    expected = expected.casefold().split()
    # OCR can attach a vertical spreadsheet grid line to a cell label.
    punctuation = ".…:\"“”《》|"
    matches = []
    for words in lines.values():
        tokens = [word["text"].strip().casefold().strip(punctuation) for word in words]
        for index in range(len(words) - len(expected) + 1):
            end = index + len(expected)
            if tokens[index:end] != expected:
                continue
            matched = words[index:end]
            left = min(int(word["left"]) for word in matched)
            top = min(int(word["top"]) for word in matched)
            right = max(int(word["left"]) + int(word["width"]) for word in matched)
            bottom = max(int(word["top"]) + int(word["height"]) for word in matched)
            matches.append(((left + right) / 2, (top + bottom) / 2))
    compact = "".join(expected)
    if not matches and compact:
        for words in lines.values():
            tokens = [word["text"].strip().casefold().strip(punctuation) for word in words]
            for start in range(len(words)):
                if not tokens[start]:
                    continue
                joined = ""
                for end in range(start + 1, len(words) + 1):
                    joined += tokens[end - 1]
                    if joined == compact:
                        matched = words[start:end]
                        left = min(int(word["left"]) for word in matched)
                        top = min(int(word["top"]) for word in matched)
                        right = max(int(word["left"]) + int(word["width"]) for word in matched)
                        bottom = max(int(word["top"]) + int(word["height"]) for word in matched)
                        matches.append(((left + right) / 2, (top + bottom) / 2))
                        break
                    if not compact.startswith(joined):
                        break
    if not matches:
        return None
    if occurrence == "unique":
        return matches[0] if len(matches) == 1 else None
    ordered = sorted(matches, key=lambda pt: (round(pt[1] / 12), pt[0]))
    if occurrence == "first":
        return ordered[0]
    if occurrence == "last":
        return ordered[-1]
    raise StepError("click_craft_canvas_text occurrence must be unique, first or last")


def click(ctx, args):
    return verify(ctx, args, click_text=True)


def verify(ctx, args, *, click_text=False):
    allowed = {"contains", "name", "language", "region", "action", "occurrence", "offset"} if click_text else {"contains", "pattern", "name", "language", "region"}
    allowed.add("relative_region")
    if not isinstance(args, dict) or set(args) - allowed:
        raise StepError("assert_craft_canvas_text expects contains or pattern, name and optional language and region")
    expected, pattern_text, name = args.get("contains"), args.get("pattern"), args.get("name")
    language = args.get("language", "eng")
    region = args.get("region")
    relative = args.get("relative_region")
    if relative is not None:
        if (region is not None or not isinstance(relative, dict)
                or set(relative) != {"x", "y", "width", "height"}
                or any(type(value) not in (float, int) or not 0 <= value <= 1 for value in relative.values())
                or not relative["width"] or not relative["height"]
                or relative["x"] + relative["width"] > 1 or relative["y"] + relative["height"] > 1):
            raise StepError("Expected a fractional rectangle inside the Craft frame, without a pixel region")
    action = args.get("action", "click")
    occurrence = args.get("occurrence", "unique")
    offset = args.get("offset")
    if click_text:
        if not isinstance(expected, str) or not expected.strip():
            raise StepError("click_craft_canvas_text expects non-empty contains text")
        if action not in {"click", "double"}:
            raise StepError("click_craft_canvas_text action must be click or double")
        if occurrence not in {"unique", "first", "last"}:
            raise StepError("click_craft_canvas_text occurrence must be unique, first or last")
        if offset is not None and (not isinstance(offset, dict) or set(offset) != {"dx", "dy"}
                or any(type(value) is not int for value in offset.values())):
            raise StepError("click_craft_canvas_text offset expects integer dx and dy")
        compiled = None
    else:
        has_contains = isinstance(expected, str) and bool(expected.strip())
        has_pattern = isinstance(pattern_text, str) and bool(pattern_text.strip())
        if has_contains == has_pattern:
            raise StepError("assert_craft_canvas_text expects exactly one of contains or pattern")
        compiled = re.compile(pattern_text, re.IGNORECASE) if has_pattern else None
    if not isinstance(name, str) or not name.replace("-", "").isalnum():
        raise StepError("Expected a simple artifact name")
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
    if relative is not None:
        region = {key: value * (right - left if key in ("x", "width") else bottom - top)
                  for key, value in relative.items()}
    if region is not None:
        x = (right if region["x"] < 0 else left) + region["x"]
        y = (bottom if region["y"] < 0 else top) + region["y"]
        if not (left <= x and top <= y and x + region["width"] <= right and y + region["height"] <= bottom):
            raise StepError("Craft OCR region must fit inside the visible frame")
        left, top, right, bottom = x, y, x + region["width"], y + region["height"]
    pad = 16 if region is not None else 0
    path = ctx.case_dir / f"{name}.png"
    report = path.with_suffix(".tsv" if click_text else ".txt")

    def recognize(crop_path, psm):
        command = ["tesseract", str(crop_path), "stdout", "-l", language, "--psm", psm]
        if click_text:
            # Do not depend on an installed tessdata/configs/tsv file.
            command.extend(["-c", "tessedit_create_tsv=1", "-c", "tessedit_create_txt=0"])
        return subprocess.check_output(command, encoding="utf-8", timeout=15)

    def read_text(text):
        if compiled is not None:
            normalized = " ".join(text.split())
            if compiled.search(normalized):
                return f"Matched {pattern_text!r} on the installed editor canvas: {normalized}"
        elif "".join(expected.split()).casefold() in "".join(text.split()).casefold():
            return f"Read {expected!r} on the installed editor canvas"
        return None

    def match(text):
        return text_center(text, expected, occurrence=occurrence) if click_text else read_text(text)

    for attempt in range(3):
        # Preserve the CSS crop across retries. At a single raster scale a
        # field border can make OCR drop the entire placeholder line.
        scale = (4 if region is not None else 2) + attempt
        resample = Image.Resampling.LANCZOS
        if region is not None and attempt == 2:
            # Avoid ringing on small text at fit-page zoom.
            resample = Image.Resampling.BILINEAR
        session.screenshot(path)
        with Image.open(path) as image:
            sx, sy = image.width / bounds["width"], image.height / bounds["height"]
            sample = image.crop((round(left * sx), round(top * sy), round(right * sx), round(bottom * sy)))
            if region is not None:
                sample = sample.convert("L")
                if relative is not None:
                    sample = ImageOps.autocontrast(sample)
            crop = path.with_suffix(".crop.png")
            resized = sample.resize((sample.width * scale, sample.height * scale), resample)
            if pad:
                fill = resized.getpixel((0, 0)) if resized.width and resized.height else 255
                resized = ImageOps.expand(resized, border=pad, fill=fill)
            resized.save(crop)
        text = recognize(crop, "6" if region is not None else "11")
        report.write_text(text, encoding="utf-8")
        found = match(text)
        if found is None and region is None:
            # Alternate segmentation can recover text that sparse OCR splits across regions.
            alternate_text = recognize(crop, "3" if click_text else "6")
            found = match(alternate_text)
            if found is None and not click_text:
                alternate_text = recognize(crop, "3")
                found = match(alternate_text)
            if found is not None:
                report.write_text(alternate_text, encoding="utf-8")
        if found is None:
            # Sparse OCR on a crop avoids joining adjacent labels. For the
            # whole frame, remove tinted fills so form values remain legible.
            fallback_crop = crop
            if region is None:
                fallback_crop = path.with_suffix(".ink.png")
                ink = sample.convert("L").point(lambda value: 0 if value < 110 else 255)
                ink.resize((ink.width * scale, ink.height * scale), Image.Resampling.LANCZOS).save(fallback_crop)
            fallback_text = recognize(fallback_crop, "11")
            found = match(fallback_text)
            if found is None and relative is not None and language == "chi_sim":
                # Retain the antialiased strokes of small Chinese text. On
                # macOS the sparse recognizer can read the field border as ink.
                binary = path.with_suffix(".binary.png")
                resized.point(lambda value: 0 if value < 220 else 255).save(binary)
                fallback_text = recognize(binary, "6")
                found = match(fallback_text)
            if (found is None and relative is not None and not click_text and language == "eng"
                    and sample.height <= 64 and sample.width <= 640):
                # Fit-page footers can have only five pixels of x-height. Give
                # the stems more vertical samples without changing the region
                # or text match. Never use this transform to locate clicks.
                tall = path.with_suffix(".tall.png")
                enlarged = sample.resize((round(sample.width * 6.5), sample.height * 10),
                                         Image.Resampling.BILINEAR)
                ImageOps.expand(enlarged, border=pad, fill=255).save(tall)
                fallback_text = recognize(tall, "6")
                found = match(fallback_text)
                if found is None:
                    spaced = _space_footer(sample)
                    spaced = spaced.resize((spaced.width * 5, spaced.height * 8), Image.Resampling.BILINEAR)
                    line = path.with_suffix(".spaced.png")
                    ImageOps.expand(spaced, border=pad, fill=255).save(line)
                    fallback_text = recognize(line, "6")
                    found = match(fallback_text)
            if found is None and (click_text or relative is not None):
                # Automatic segmentation can separate a form value or menu item that sparse OCR joins to adjacent chrome.
                fallback_text = recognize(fallback_crop, "3")
                found = match(fallback_text)
            if found is not None:
                report.write_text(fallback_text, encoding="utf-8")
        if found is not None:
            if not click_text:
                return found
            from .craft_canvas_input import point

            x, y = found
            dx, dy = (offset["dx"], offset["dy"]) if offset is not None else (0, 0)
            point_args = {"x": round(left - bounds["left"] + (x - pad) / (sx * scale)) + dx,
                          "y": round(top - bounds["top"] + (y - pad) / (sy * scale)) + dy}
            if action != "click":
                point_args["action"] = action
            point(ctx, point_args)
            return f"Clicked {expected!r} on the installed editor canvas"
        if attempt < 2:
            time.sleep(0.25)
    if click_text:
        raise StepError(f"Expected one visible {expected!r} on the installed editor canvas. See {name}.tsv.")
    target_desc = repr(pattern_text) if compiled is not None else repr(expected)
    raise StepError(f"Did not read {target_desc} on the installed editor canvas: {text.strip()}")
