"""Independent file-format checks for actual PDF/DOCX exports."""
import io
import json
from pathlib import Path
import xml.etree.ElementTree as ET
import zipfile

from .steps import StepError

EXPORT_KINDS = {"pdf", "docx", "png-doc", "drawio", "drawio-png", "testing-pdf", "testing-docx", "visio-review-pdf"}


VISIO_DRAWIO_KINDS = {"visio-drawio-all", "visio-drawio-current", "visio-drawio-legacy"}
EXPORT_KINDS |= VISIO_DRAWIO_KINDS | {
    "drawio-edited-label", "pdfcraft-inserted-page", "project-schedule-xlsx", "visio-drawio-edit", "visio-drawio-shape", "visio-vsdx-edit",
    "pdfcraft-reordered-review", "pdfcraft-single-page-review",
    "pdfcraft-protected-form", "pdfcraft-recovered-form", "pdfcraft-form-revisions",
    "pdfcraft-draft-form", "pdfcraft-filled-form", "pdfcraft-text-markup", "pdfcraft-text-markup-single", "pdfcraft-redacted-review",
    "pdfcraft-split-part", "pdfcraft-extracted-part",
    "craft-document-pdf", "deckcraft-edited-pdf",
}
RASTER_EDIT_KINDS = {"taoffice-raster-png", "taoffice-raster-jpeg"}
EXPORT_KINDS |= RASTER_EDIT_KINDS


def inspect_raster_copy(path, kind):
    from PIL import Image

    with Image.open(path) as image:
        width, height = image.size
        if kind == "taoffice-raster-jpeg":
            if image.format != "JPEG" or (width, height) != (12, 8) or image.getexif().get(274, 1) != 1:
                raise StepError("JPEG copy did not retain the edited orientation")
            if max(abs(actual - wanted) for actual, wanted in zip(image.convert("RGB").getpixel((3, 3)), (94, 61, 26))) > 6:
                raise StepError("JPEG copy did not preserve its source color")
        else:
            if image.format != "PNG" or (width, height) != (6, 8):
                raise StepError("PNG copy has the wrong format or crop dimensions")
            pixels = image.convert("RGBA")
            if pixels.getpixel((1, 1)) != (229, 62, 62, 255):
                raise StepError("PNG copy lost the selected annotation")
            if pixels.getpixel((2, 2)) != (63, 124, 70, 149):
                raise StepError("PNG copy did not preserve original pixel color and opacity")
    return {"format": kind, "width": width, "height": height}


def inspect_png_document(path):
    """The whole-document PNG must rasterize at the shared 300 DPI standard.

    A 96 DPI capture renders Mermaid/drawio diagrams as blurry 1:1 pixels.
    The export lays the document out at a fixed 800 CSS px width and scales it
    by 300/96 with graceful degradation for long documents; a capture below
    2x cannot be a normal-length export at the required density.
    """
    from PIL import Image, ImageStat

    with Image.open(path) as image:
        if image.format != "PNG":
            raise StepError(f"Document PNG has an unexpected format: {image.format}")
        width, height = image.size
        rgb = image.convert("RGB")
    scale = width / 800
    if not (2.0 <= scale <= 300 / 96 + 0.01):
        raise StepError(f"Document PNG was rasterized at {scale:.2f}x instead of the 300 DPI standard")
    if width * height > 40_000_000 or max(width, height) > 32_700:
        raise StepError("Document PNG exceeds the safe canvas limits")
    if max(ImageStat.Stat(rgb).stddev) < 3:
        raise StepError("Document PNG is blank")
    return {"width": width, "height": height, "scale": round(scale, 3)}


def inspect_swimlane_png(path):
    import numpy as np
    from PIL import Image

    with Image.open(path) as image:
        width, height = image.size
        # The reference sheet is 466×276 CSS px. Allow for WebView bounds rounding.
        if image.format != "PNG" or abs(width - 1457) > 12 or abs(height - 863) > 12:
            raise StepError(f"draw.io PNG has an unexpected format or resolution: {image.format} {width}×{height}")
        rgba = np.asarray(image.convert("RGBA"))
    rgb, alpha = rgba[:, :, :3].astype(np.int16), rgba[:, :, 3]
    y, x = np.where((np.max(np.abs(rgb - (255, 242, 204)), axis=2) <= 3) & (alpha > 240))
    if x.size < 20_000:
        raise StepError("draw.io PNG lost the yellow request node")
    left, right, top, bottom = x.min(), x.max(), y.min(), y.max()
    label = (np.max(rgb, axis=2) <= 100) & (alpha > 100)
    label_pixels = label[top + 25:bottom - 25, left + 25:right - 25].sum()
    if label_pixels < 100:
        raise StepError("draw.io PNG lost the request label")
    return {"width": width, "height": height, "yellowNodePixels": int(x.size), "labelPixels": int(label_pixels)}


def raster_grid_pixels(image):
    # The fixture's original bitmap has red/blue grid lines. Diagram outlines
    # and a nonblank page alone cannot prove that this separate image survived.
    width = min(800, image.width)
    sample = image.resize((width, max(1, round(image.height * width / image.width))))
    red = blue = 0
    for r, g, b in sample.getdata():
        red += r > g + 50 and r > b + 70 and g < 160
        blue += b > r + 60 and b > g + 30 and g < 160
    return {"red": red, "blue": blue}


def inspect_quality(path, kind):
    contacts = {
        "pdfcraft-protected-form": "Protected contact",
        "pdfcraft-recovered-form": "Contact from encrypted draft",
        "pdfcraft-form-revisions": "Second revision",
    }
    if kind in contacts:
        from .pdf_review_quality import inspect_form
        return inspect_form(path, contacts[kind], protected=kind != "pdfcraft-form-revisions")
    if kind == "pdfcraft-draft-form":
        from .pdf_review_quality import inspect_draft_form
        return inspect_draft_form(path)
    if kind == "pdfcraft-filled-form":
        from .pdf_review_quality import inspect_filled_form
        return inspect_filled_form(path)
    if kind in {"pdfcraft-text-markup", "pdfcraft-text-markup-single"}:
        from .pdf_review_quality import inspect_markup
        expected = ["/Highlight", "/Underline"] if kind == "pdfcraft-text-markup" else ["/Underline"]
        return inspect_markup(path, expected)
    if kind == "pdfcraft-redacted-review":
        from .pdf_review_quality import inspect_redacted_review
        return inspect_redacted_review(path)
    if kind == "pdfcraft-split-part":
        from .pdf_review_quality import inspect_split_part
        return inspect_split_part(path)
    if kind == "pdfcraft-extracted-part":
        from .pdf_review_quality import inspect_extracted_part
        return inspect_extracted_part(path)
    if kind in {"pdfcraft-reordered-review", "pdfcraft-single-page-review"}:
        from .pdf_review_quality import inspect
        return inspect(path, reordered=kind == "pdfcraft-reordered-review")
    if kind == "drawio-edited-label":
        from .visio_drawio_quality import edited_pages
        pages = edited_pages(path)
        intake = pages[0].find(".//*[@id='intake']")
        if intake is None or intake.get("label") != "q":
            raise StepError("Saved diagram is missing the new intake label")
        return {"label": intake.get("label")}
    if kind == "pdfcraft-inserted-page":
        from pypdf import PdfReader
        pages = PdfReader(path, strict=True).pages
        texts = [page.extract_text().strip() for page in pages]
        if texts != ["Quarterly report", "Revenue by region\nReport notes", ""]:
            raise StepError(f"Unexpected PDF pages after appending: {texts}")
        last = pages[2]
        contents = last.get_contents()
        if last.cropbox != pages[1].cropbox or (contents is not None and contents.get_data().strip()):
            raise StepError("The appended page must be blank and match the preceding page size")
        return {"pages": texts}
    if kind in {"craft-document-pdf", "deckcraft-edited-pdf"}:
        from pypdf import PdfReader
        pages = PdfReader(path, strict=True).pages
        has_content = []
        for page in pages:
            contents = page.get_contents()
            has_content.append(contents is not None and bool(contents.get_data().strip()))
        if kind == "deckcraft-edited-pdf" and (len(pages) != 3 or not has_content[0]):
            raise StepError(f"Expected three slide pages and original slide content, found {len(pages)} pages.")
        if not any(has_content):
            raise StepError("The exported PDF has no page content.")
        return {"pages": len(pages), "pagesWithContent": sum(has_content)}
    if kind in RASTER_EDIT_KINDS:
        return inspect_raster_copy(path, kind)
    if kind == "project-schedule-xlsx":
        from .project_workbook_quality import inspect_project_workbook
        return inspect_project_workbook(path)
    if kind == "visio-drawio-edit":
        from .visio_drawio_quality import inspect_edited_drawio
        return inspect_edited_drawio(path)
    if kind == "visio-drawio-shape":
        from .visio_drawio_quality import inspect_added_shape
        return inspect_added_shape(path)
    if kind == "visio-vsdx-edit":
        from .visio_drawio_quality import inspect_vsdx
        return inspect_vsdx(path)
    if kind in VISIO_DRAWIO_KINDS:
        from .visio_drawio_quality import inspect_visio_drawio
        return inspect_visio_drawio(path, kind)
    if kind == "visio-review-pdf":
        from .visio_review_quality import inspect_visio_review
        return inspect_visio_review(path)
    if kind == "drawio-png":
        return inspect_swimlane_png(path)
    if kind == "png-doc":
        return inspect_png_document(path)
    if kind in {"testing-pdf", "testing-docx"}:
        from .markdown_testing_quality import inspect_testing
        return inspect_testing(path, kind)
    if kind == "drawio":
        from .drawio_export_quality import inspect_drawio
        return inspect_drawio(path)
    data = Path(path).read_bytes()
    if kind == "pdf":
        from pypdf import PdfReader
        from PIL import ImageStat
        reader = PdfReader(io.BytesIO(data), strict=True)
        if len(reader.pages) < 3:
            raise StepError("Quality PDF must retain the complete multi-page document")
        pages = []
        extracted_pages = []
        for page in reader.pages:
            width, height = float(page.mediabox.width), float(page.mediabox.height)
            if abs(width - 595.28) > 1 or abs(height - 841.89) > 1:
                raise StepError("PDF lost the selected A4 portrait paper size")
            draws = [operands[0] for operands, operator in page.get_contents().operations if operator == b"Do"]
            if len(draws) != 1:
                raise StepError("PDF must contain one complete rendered page image")
            image = page.images[draws[0]].image.convert("RGB")
            dpi = min(image.width / (width / 72), image.height / (height / 72))
            if dpi < 299 or max(ImageStat.Stat(image).stddev) < 3:
                raise StepError("PDF page is blank or below 300 DPI")
            pages.append(dict(width=image.width, height=image.height, dpi=dpi, rasterGridPixels=raster_grid_pixels(image)))
            extracted_pages.append(page.extract_text() or "")
        if any(sum(page["rasterGridPixels"][color] for page in pages) < 250 for color in ("red", "blue")):
            raise StepError("PDF lost the original raster grid pixels")
        text = "\n".join(extracted_pages)
        for required in ["Readable text", "中文检索", "café", "é", "😀", "用户 User", "No printer required", "Paragraph 20"]:
            if required not in text:
                raise StepError("PDF lost searchable Unicode text: " + required)
        if text.count("Paragraph 20:") != 1:
            raise StepError("PDF text layer duplicated the final paragraph across page slices")
        return dict(pages=pages, pageCount=len(pages), printerIndependentArtifact=True,
                    searchableUnicode=True, extractedPages=extracted_pages)
    if kind != "docx":
        raise StepError("Expected PDF or DOCX quality artifact")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if archive.testzip():
            raise StepError("DOCX ZIP checksum failed")
        xml = ET.fromstring(archive.read("word/document.xml"))
        if "Paragraph 20" not in "".join(xml.itertext()):
            raise StepError("Word export lost the end of the document")
        settings = archive.read("word/settings.xml")
        if b"doNotAutoCompressPictures" not in settings:
            raise StepError("Word export allows automatic picture compression")
        from .markdown_docx_quality import inspect_diagrams, inspect_vector_text
        diagrams = inspect_diagrams(archive, minimum_dpi=590)
        vectors = [name for name in archive.namelist() if name.startswith("word/media/") and name.endswith(".svg")]
        if len(vectors) != 3:
            raise StepError("Word must preserve both Mermaid diagrams and the SVG image as vectors")
        labels = []
        positioned_runs = 0
        for name in vectors:
            svg = ET.fromstring(archive.read(name))
            if any(node.tag.rsplit("}", 1)[-1] in {"foreignObject", "style"} for node in svg.iter()):
                raise StepError("Word vector still depends on HTML or scoped CSS")
            positioned_runs += inspect_vector_text(svg)
            for node in svg.iter():
                if node.tag.rsplit("}", 1)[-1] == "text" and "".join(node.itertext()).strip():
                    if not node.get("font-size") or not node.get("fill"):
                        raise StepError("Word label has no explicit font size/color")
                    child = next((span for span in node.iter() if span is not node and span.tag.rsplit("}", 1)[-1] == "tspan" and "".join(span.itertext()).strip()), None)
                    if child is not None and child.get("stroke") == "none" and node.get("stroke") != "none":
                        raise StepError("Word text owner still inherits the box outline instead of label paint")
                    labels.append("".join(node.itertext()))
        for label in ["加载配置", "权限检查", "保存历史", "显示错误", "用户 User", "数据库 Database", "原始矢量文字"]:
            if not any(label in text for text in labels):
                raise StepError("Word vector lost label: " + label)
        from PIL import Image
        rasters = [Image.open(io.BytesIO(archive.read(name))).size for name in archive.namelist() if name.endswith(".png") and name.startswith("word/media/")]
        if (1600, 800) not in rasters:
            raise StepError("Word export downsampled the original raster image")
        return dict(vectorCount=len(vectors), labels=labels, diagrams=diagrams, originalRasterSize=[1600, 800],
                    positionedRuns=positioned_runs)


def native(ctx, args):
    if not isinstance(args, dict) or set(args) != {"path", "kind"} or args["kind"] not in EXPORT_KINDS:
        raise StepError("assert_export_quality expects a path and a supported artifact kind")
    if getattr(ctx, "dry_run", False):
        return "dry-run export quality"
    path = Path(args["path"]).resolve()
    if not path.is_relative_to(ctx.case_dir.parent.resolve()):
        raise StepError("Export quality path is outside the retained run")
    result = inspect_quality(path, args["kind"])
    (ctx.case_dir / (args["kind"] + "-quality.json")).write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    return "Independent export quality matched: " + args["kind"]


def browser(ctx, args):
    if not isinstance(args, dict) or set(args) != {"path", "kind"} or args["kind"] not in EXPORT_KINDS:
        raise StepError("assert_export_quality expects a path and a supported artifact kind")
    if getattr(ctx, "dry_run", False):
        return
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    root = manifest.get("root", "").rstrip("/")
    target = str(args["path"])
    if manifest.get("mode") != "browser" or not root or not target.startswith(root + "/"):
        raise StepError("Browser export quality assertions require a path under the browser fixture root")
    content = ctx.page.evaluate("""async (path) => {
        const { vfsReadBytes } = await import('/src/stubs/localVfs.ts');
        return Array.from(new Uint8Array(await vfsReadBytes(path)));
    }""", target)
    temp = ctx.case_dir / f"vfs-{ctx.step_index}-{Path(target).name}"
    temp.write_bytes(bytes(content))
    result = inspect_quality(temp, args["kind"])
    (ctx.case_dir / (args["kind"] + "-quality.json")).write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
