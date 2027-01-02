"""Small file-open fixtures: real native bytes or isolated browser VFS, never viewer state."""
from __future__ import annotations

import base64
import hashlib
import json
import io
import socket
import wave
import zipfile
from pathlib import Path
from typing import Any
from uuid import uuid4

from . import platform_workspace_root, mail_server
from .taoffice_7z import archive as seven_zip_fixture
from .taoffice_archive_extraction import archive as resumable_zip_fixture
from .taoffice_locked_pdf import document as locked_pdf_fixture
from .taoffice_pdf import document as pdf_fixture
from .taoffice_tar import archives as tar_fixtures, compressed_text
from .taoffice_media_file import large_webm
from .taoffice_workbook import fixtures as workbook_fixtures, legacy_fixtures, macro_fixture, recovery_fixture
from .explorer_files import PNG

TEXT = "File open original\nSecond line\n中文\n"
SAVED = "File open saved\nSecond line\n中文\n"
SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><script>window.FILE_OPEN_SVG_UNSAFE=true</script><rect width="120" height="80" fill="#2563eb" onload="alert(1)"/><image href="https://example.invalid/tracker.png"/></svg>\n'
SVG_SAVED = '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90"><rect width="160" height="90" fill="#16a34a"/></svg>\n'
# Editable text just above the 512 KiB localStorage draft cap, so "keep draft"
# must fall back to the native Notepad snapshot / browser stub backup store.
DRAFT_LARGE = "".join(
    f"Draft recovery line {index:05d} - The quick brown fox jumps over the lazy dog.\n"
    for index in range(10_000)
)
MARKDOWN = "# File open Markdown\n\n**Rendered bold** and `inline code`.\n\nMath: $x^2$ and $$\\frac{1}{2}$$.\n\n## Details\n\n![Original](assets/pixel.png)\n\n- [ ] First task\n\n```mermaid\nflowchart LR\n  Explorer --> OpenFile --> Viewer\n```\n"
MARKDOWN_TABLE = "# Live table\n\n| **Heading** | Link | Safety |\n| :--- | :---: | ---: |\n| **bold** *italic* ~~removed~~ `code` $x^2$ | [safe](https://example.test) | [bad](javascript:alert(1)) <img src=\"assets/pixel.png\" onerror=\"window.TABLE_UNSAFE=true\"> |\n| Keep \\| pipe | <u>underline</u><br>next | untouched |\n"
HTML = '''<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="assets/local.css"></head><body><h1>File open HTML</h1><div id="resource">Local resource</div><img id="pixel" src="assets/pixel.png"><a href="next.html">Next local page</a><a href="https://example.invalid/external">External browser</a><script>
window.addEventListener("load", function () {
  console.log("FILE_OPEN_SCRIPT_OK");
  console.log("FILE_OPEN_RESOURCES " + getComputedStyle(document.getElementById("resource")).color + " " + document.getElementById("pixel").naturalWidth);
  try { console.log("FILE_OPEN_PARENT_BAD " + parent.document.title); } catch (_) { console.log("FILE_OPEN_PARENT_BLOCKED"); }
  fetch("https://example.invalid/file-open-blocked").then(function () { console.error("FILE_OPEN_NETWORK_BAD"); }).catch(function () { console.log("FILE_OPEN_NETWORK_BLOCKED"); });
});
</script></body></html>'''
HTML_SAVE_MARKER = "<!-- QA_SAVE_MARKER -->"
HTML_SAVED = HTML + HTML_SAVE_MARKER
HTML_CLOSE_SAVED = HTML_SAVED + "<!-- R02_CLOSE_SAVE -->"
MAIL_TEXT = "Mail attachment read-only fixture.\nSave locally before editing.\n"
TAOFFICE_ASSETS = Path(__file__).resolve().parents[6] / "qa-ui-auto-tests/fixtures/taoffice"


def workspace(root: str) -> str:
    return json.dumps({"version": 1, "activeWorkspaceId": "default-workspace", "createdNodes": [], "workspaces": [{
        "id": "default-workspace", "name": "File open workspace", "description": "", "isDefault": True,
        "rootFolders": [{"id": "file-open-root", "name": "file-open-files", "path": root, "addedAt": 1}],
        "pinnedSessionIds": [], "activeLeftToolWindow": "project", "bottomDock": {"open": False, "activeTool": "terminal", "heightPx": 220},
        "openTabs": [], "activeTabId": "",
    }]}, ensure_ascii=False)


def setup(ctx: Any) -> None:
    from . import local_html_access
    if ctx.case_id in local_html_access.FROZEN_OFFLINE:
        local_html_access.setup_offline(ctx)
    platform_workspace_root.setup(ctx)
    native = (ctx.cfg.get("app") or {}).get("mode") == "native"
    root = ctx.values["platform_workspace_root"] + "/file-open-" + uuid4().hex[:10]
    files = {
        "notes.txt": TEXT.encode(), "recovery.txt": b"Recovery disk original\n", "retry.txt": b"Retry original\n",
        "draft-large.txt": DRAFT_LARGE.encode(),
        "binary.txt": b"\x00\xff\x00binary", "unsafe.svg": SVG.encode(), "live.md": MARKDOWN.encode(),
        "table.md": MARKDOWN_TABLE.encode(),
        "report.html": HTML.encode(), "next.html": b"<!doctype html><h1>Next local page</h1>",
        "batch.html": b"<!doctype html><html><body><h1>Batch local HTML</h1></body></html>",
        "assets/local.css": b"#resource { color: rgb(12, 34, 56); }", "assets/pixel.png": PNG,
        "src/sample.ts": b"export const fileOpenSource = true;\n", "unsupported.bin": b"\x00\xff\x10",
    }
    # The new local-preview case alone owns the additional HTM fixture; do not
    # change Explorer contents or assumptions for any older file-open case.
    if ctx.case_id == "TC-BV2-005":
        files["preview-owner.htm"] = b"<!doctype html><h1>Core preview owner</h1>"
    from .. import offline_workspace_report
    if ctx.case_id in offline_workspace_report.PHASES:
        offline_workspace_report.prepare(ctx, files)
    if ctx.case_id == "TC-BV2-OFFLINE-NAV-001":
        from ..html_asset_observation import asset_files
        files.update(asset_files())
        ctx.values["file_open_assets_sha"] = hashlib.sha256(files["asset-check.htm"]).hexdigest()
    if ctx.case_id in {"TC-BV2-OFFLINE-TEMP-001", "TC-BV2-OFFLINE-TEMP-002"}:
        report = (b'<!doctype html><meta charset="utf-8"><h1>Offline ZIP report</h1>'
                  b'<img src="sibling.png" alt="No sibling access">'
                  b'<script>document.body.replaceChildren()</script>')
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            bundle.writestr("review/static.htm", report)
            bundle.writestr("review/sibling.png", PNG)
        files["reports.zip"] = archive.getvalue()
        ctx.values["file_open_zip_sha"] = hashlib.sha256(archive.getvalue()).hexdigest()
        ctx.values["file_open_zip_member_sha"] = hashlib.sha256(report).hexdigest()
    if ctx.case_id == "TC-BV2-ACCESS-001":
        local_html_access.add_report(ctx, files)
    browser_origin = ctx.values.get("browser_site_origin") if isinstance(ctx.values, dict) else None
    if isinstance(browser_origin, str) and browser_origin.startswith("http://127.0.0.1:"):
        files["browser-link.md"] = (
            "# Controlled link\n\n[Open controlled B](" + browser_origin + "/b)\n"
        ).encode("utf-8")
        files["browser-link.html"] = (
            '<!doctype html><html><head><meta charset="utf-8"><title>Local controlled link</title>'
            "<style>body{font:16px sans-serif;margin:24px;padding-top:36px}a{position:fixed;top:8px;width:220px;"
            "height:36px;display:flex;align-items:center;border:1px solid #888}"
            "a#controlled-b{left:8px}a#external-public{left:250px}</style></head>"
            '<body><h1>Local controlled link</h1><a id="controlled-b" href="' + browser_origin + '/b">'
            'Open controlled B</a><a id="external-public" href="https://example.test/from-local">'
            "Open public link</a></body></html>"
        ).encode("utf-8")
        ctx.values["file_open_browser_link_sha"] = hashlib.sha256(files["browser-link.html"]).hexdigest()
    if ctx.case_id.startswith("TC-WS-ED-"):
        files["package.json"] = b'{"name":"atlas","version":"1.0.0"}\n'
        files["guide.mdown"] = b"# Atlas guide\n\n[Configuration](package.json)\n"
    if ctx.case_id in {"TC-FILE-OPEN-052", "TC-FILE-OPEN-053", "TC-UIC-040-taoffice-open-editor-focus-browser"}:
        files.update(recovery_fixture(TAOFFICE_ASSETS, ctx.values))
    if ctx.case_id == "TC-TAOFFICE-206":
        for name in ("planning-notes.docx", "quarterly.xlsx", "ppt-review.pptx"):
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
    if ctx.case_id == "TC-TAOFFICE-204":
        for name in ("planning-notes.docx", "planning-reading.docx", "ppt-review.pptx", "54542_cropped_bitmap.pptx"):
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
    craft_samples = {"TC-SURFACE-005": "VariousPictures.docx", "TC-SURFACE-006": "SalesTemplate.xlsx",
                     "TC-SURFACE-007": "54542_cropped_bitmap.pptx",
                     "TC-TAOFFICE-175": "VariousPictures.docx", "TC-TAOFFICE-176": "SalesTemplate.xlsx",
                     "TC-TAOFFICE-177": "54542_cropped_bitmap.pptx", "TC-TAOFFICE-189": "54542_cropped_bitmap.pptx"}
    if ctx.case_id in {"TC-TAOFFICE-125", "TC-TAOFFICE-180"}:
        files["VariousPictures.docx"] = (TAOFFICE_ASSETS / "VariousPictures.docx").read_bytes()
    if ctx.case_id == "TC-TAOFFICE-180":
        files["planning-reading.docx"] = (TAOFFICE_ASSETS / "planning-reading.docx").read_bytes()
    if ctx.case_id in {"TC-TAOFFICE-181", "TC-TAOFFICE-182", "TC-TAOFFICE-190", "TC-TAOFFICE-191"}:
        from .craft_system_font import excel_sample, installed_bold_family, installed_family, pdf_sample, sample
        family = installed_family()
        bold_family = installed_bold_family()
        ctx.values["office_installed_family"] = family
        ctx.values["office_installed_bold_family"] = bold_family
        if ctx.case_id == "TC-TAOFFICE-181":
            files["system-font.docx"] = sample(TAOFFICE_ASSETS, "wordcraft", family, bold_family)
            from .craft_system_font import implicit_word_sample
            files["implicit-font.docx"] = implicit_word_sample(TAOFFICE_ASSETS)
        elif ctx.case_id == "TC-TAOFFICE-182":
            files["system-font.pptx"] = sample(TAOFFICE_ASSETS, "deckcraft", family, bold_family)
        elif ctx.case_id == "TC-TAOFFICE-190":
            files["system-font.xlsx"] = excel_sample(family, bold_family)
        elif ctx.case_id == "TC-TAOFFICE-191":
            files["system-font.pdf"] = pdf_sample()
    if ctx.case_id == "TC-TAOFFICE-186":
        files["SalesTemplate.xlsx"] = (TAOFFICE_ASSETS / "SalesTemplate.xlsx").read_bytes()
        ctx.values["craft_source_sha"] = hashlib.sha256(files["SalesTemplate.xlsx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-176", "TC-TAOFFICE-186"}:
        data = (TAOFFICE_ASSETS / "macro-workbook.xlsm").read_bytes()
        files["macro-workbook-as-xlsx.xlsx"] = data
        ctx.values["craft_macro_source_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in craft_samples:
        name = craft_samples[ctx.case_id]
        files[name] = (TAOFFICE_ASSETS / name).read_bytes()
        files["second-" + name] = files[name]
        ctx.values["craft_source_sha"] = hashlib.sha256(files[name]).hexdigest()
    conflict_samples = {
        "TC-TAOFFICE-184": ("sales-analysis.xlsx", "forecast.xlsx"),
        "TC-TAOFFICE-185": ("54542_cropped_bitmap.pptx", "ppt-review.pptx"),
    }
    if ctx.case_id in conflict_samples:
        original, external = conflict_samples[ctx.case_id]
        for name in (original, external):
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
        ctx.values["craft_source_sha"] = hashlib.sha256(files[original]).hexdigest()
        ctx.values["craft_external_sha"] = hashlib.sha256(files[external]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-153", "TC-TAOFFICE-154", "TC-TAOFFICE-155", "TC-TAOFFICE-156"}:
        name = "illustrated-review.docx" if ctx.case_id in {"TC-TAOFFICE-153", "TC-TAOFFICE-154"} else "illustrated-review.pptx"
        public = "VariousPictures.docx" if name.endswith(".docx") else "54542_cropped_bitmap.pptx"
        tables = ("Bug66263-table.docx", "project-costs.docx") if name.endswith(".docx") else ()
        for fixture in (name, public, *tables):
            files[fixture] = (TAOFFICE_ASSETS / fixture).read_bytes()
    if ctx.case_id in {"TC-TAOFFICE-158", "TC-TAOFFICE-159"}:
        sample = {"TC-TAOFFICE-158": "project-costs.docx", "TC-TAOFFICE-159": "54542_cropped_bitmap.pptx"}[ctx.case_id]
        files[sample] = (TAOFFICE_ASSETS / sample).read_bytes()
    if ctx.case_id == "TC-TAOFFICE-161":
        from .large_office import create
        create(TAOFFICE_ASSETS / "VariousPictures.docx", ctx.case_dir / "large-original.docx", Path(root) / "128MiB.docx")
    if ctx.case_id in {"TC-TAOFFICE-157", "TC-TAOFFICE-160", "TC-TAOFFICE-162", "TC-TAOFFICE-166"}:
        files["SalesTemplate.xlsx"] = (TAOFFICE_ASSETS / "SalesTemplate.xlsx").read_bytes()
        ctx.values["taoffice_sales_template_sha"] = hashlib.sha256(files["SalesTemplate.xlsx"]).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-002":
        files["records.tsv"] = 'City\tNote\r\nTokyo\t"Metro, East"\r\nParis\t"Line 1\nLine 2"\r\n'.encode()
    if ctx.case_id == "TC-TAOFFICE-004":
        # 4x3 LZW TIFF, every pixel RGB(29, 81, 144).
        files["swatch.tif"] = base64.b64decode(
            "SUkqABoAAACAB0opCBQSBwWEQeFQaGQlIQEKAAABAwABAAAABAAAAAEBAwABAAAAAwAAAAIBAwADAAAAmAAAAAMBAwAB"
            "AAAABQAAAAYBAwABAAAAAgAAABEBBAABAAAACAAAABUBAwABAAAAAwAAABYBAwABAAAAAwAAABcBBAABAAAAEgAAABwBAwABAAAAAQAAAAAAAAAIAAgACAA="
        )
    if ctx.case_id in {"TC-TAOFFICE-051", "TC-TAOFFICE-052"}:
        archive, large_sha = resumable_zip_fixture(TEXT.encode(), native=native)
        files["transfer.zip"] = archive
        ctx.values["taoffice_extraction_archive_sha"] = hashlib.sha256(archive).hexdigest()
        ctx.values["taoffice_extraction_large_sha"] = large_sha
        ctx.values["taoffice_extraction_first_bytes"] = len(TEXT.encode())
    if ctx.case_id == "TC-TAOFFICE-006":
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            bundle.writestr("notes/readme.txt", TEXT)
            bundle.writestr("images/pixel.png", PNG)
        files["bundle.zip"] = archive.getvalue()
        rejected = io.BytesIO()
        with zipfile.ZipFile(rejected, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            bundle.writestr("file.txt", "First entry is safe.")
            bundle.writestr("../notes.txt", "This entry must be rejected.")
        files["unsafe.zip"] = rejected.getvalue()
    if ctx.case_id == "TC-TAOFFICE-115":
        for name, member in (("signed-sample.apk", "assets/readme.txt"), ("signed-library.jar", "data/readme.txt")):
            extension = name.rsplit(".", 1)[-1]
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
            ctx.values[f"taoffice_{extension}_sha"] = hashlib.sha256(files[name]).hexdigest()
            with zipfile.ZipFile(io.BytesIO(files[name])) as signed:
                ctx.values[f"taoffice_{extension}_entry_sha"] = hashlib.sha256(signed.read(member)).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-117":
        ctx.values["file_open_recovery_sha"] = hashlib.sha256(files["recovery.txt"]).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-009":
        files.update(tar_fixtures(TEXT.encode(), PNG))
        ctx.values["taoffice_tar_sha"] = hashlib.sha256(files["quarterly.TAR.GZ"]).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-010":
        files["notes-backup.txt.GZ"] = compressed_text(TEXT.encode())
        ctx.values["taoffice_gzip_sha"] = hashlib.sha256(files["notes-backup.txt.GZ"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-011", "TC-TAOFFICE-012"}:
        files["records.7Z"] = seven_zip_fixture()
        ctx.values["taoffice_7z_sha"] = hashlib.sha256(files["records.7Z"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-013", "TC-TAOFFICE-014"}:
        files["records.RAR"] = (TAOFFICE_ASSETS / "records.RAR").read_bytes()
        ctx.values["taoffice_rar_sha"] = hashlib.sha256(files["records.RAR"]).hexdigest()
        ctx.values["taoffice_rar_text_sha"] = hashlib.sha256((TEXT * 32).encode()).hexdigest()
        if native:
            for name in ("legacy.rar", "locked.rar"):
                files[name] = (TAOFFICE_ASSETS / name).read_bytes()
    if ctx.case_id in {"TC-TAOFFICE-003", "TC-TAOFFICE-005"}:
        wav = io.BytesIO()
        with wave.open(wav, "wb") as audio:
            audio.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
            audio.writeframes(bytes(32000))
        files["sample.wav"] = wav.getvalue()
        files["damaged.wav"] = b"Invalid WAV fixture"
        ctx.values["taoffice_wav_sha"] = hashlib.sha256(files["sample.wav"]).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-001":
        files["Build.mppx"] = b'<Project xmlns="http://schemas.microsoft.com/project"><Name>Build</Name></Project>'
        files["Review.mpx"] = (TAOFFICE_ASSETS / "linked-tasks.mpx").read_bytes()
    if ctx.case_id in {
        "TC-SURFACE-008", "TC-WS-ED-005", "TC-TAOFFICE-178", "TC-TAOFFICE-187", "TC-TAOFFICE-188", "TC-TAOFFICE-007", "TC-TAOFFICE-008", "TC-TAOFFICE-033", "TC-TAOFFICE-034",
        "TC-TAOFFICE-145", "TC-TAOFFICE-146", "TC-TAOFFICE-147", "TC-TAOFFICE-148",
    }:
        files["report.pdf"] = pdf_fixture()
        if ctx.case_id in {"TC-SURFACE-008", "TC-TAOFFICE-178"}:
            files["second/report.pdf"] = files["report.pdf"]
        files["locked.pdf"] = locked_pdf_fixture()
        files["damaged.pdf"] = b"This is not a PDF."
        ctx.values["taoffice_pdf_sha"] = hashlib.sha256(files["report.pdf"]).hexdigest()
        ctx.values["taoffice_locked_pdf_sha"] = hashlib.sha256(files["locked.pdf"]).hexdigest()
    if ctx.case_id in {
        "TC-TAOFFICE-015", "TC-TAOFFICE-016", "TC-TAOFFICE-019", "TC-TAOFFICE-020",
        "TC-TAOFFICE-063", "TC-TAOFFICE-064", "TC-TAOFFICE-072", "TC-TAOFFICE-073",
        "TC-TAOFFICE-089", "TC-TAOFFICE-093", "TC-TAOFFICE-094",
        "TC-TAOFFICE-097", "TC-TAOFFICE-098", "TC-TAOFFICE-133", "TC-TAOFFICE-134",
        "TC-TAOFFICE-137", "TC-TAOFFICE-138",
        "TC-TAOFFICE-143", "TC-TAOFFICE-144",
        "TC-TAOFFICE-151", "TC-TAOFFICE-152",
        "TC-TAOFFICE-165", "TC-TAOFFICE-168", "TC-TAOFFICE-169", "TC-TAOFFICE-170", "TC-TAOFFICE-171", "TC-TAOFFICE-172", "TC-TAOFFICE-173",
        "TC-TAOFFICE-192", "TC-TAOFFICE-193", "TC-TAOFFICE-203",
    }:
        files.update(workbook_fixtures(TAOFFICE_ASSETS, ctx.values))
    if ctx.case_id == "TC-TAOFFICE-090":
        files.update(recovery_fixture(TAOFFICE_ASSETS, ctx.values))
    if ctx.case_id in {"TC-TAOFFICE-035", "TC-TAOFFICE-036"}:
        files.update(workbook_fixtures(TAOFFICE_ASSETS, ctx.values, forecast=True))
    if ctx.case_id in {"TC-TAOFFICE-049", "TC-TAOFFICE-050"}:
        files.update(legacy_fixtures(TAOFFICE_ASSETS, ctx.values))
    if ctx.case_id in {"TC-TAOFFICE-107", "TC-TAOFFICE-108"}:
        files["macro-notes.docm"] = (TAOFFICE_ASSETS / "macro-notes.docm").read_bytes()
        ctx.values["taoffice_macro_word_sha"] = hashlib.sha256(files["macro-notes.docm"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-109", "TC-TAOFFICE-110"}:
        files.update(macro_fixture(TAOFFICE_ASSETS, ctx.values))
    if ctx.case_id == "TC-TAOFFICE-134":
        files.update(macro_fixture(TAOFFICE_ASSETS, {}))
        ctx.values["taoffice_macro_excel_sha"] = hashlib.sha256(files["macro-workbook.xlsm"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-105", "TC-TAOFFICE-106"}:
        files["sales-analysis.xlsx"] = (TAOFFICE_ASSETS / "sales-analysis.xlsx").read_bytes()
        ctx.values["taoffice_sales_sha"] = hashlib.sha256(files["sales-analysis.xlsx"]).hexdigest()
    if ctx.case_id in {
        "TC-WS-ED-005", "TC-TAOFFICE-017", "TC-TAOFFICE-018", "TC-TAOFFICE-065", "TC-TAOFFICE-079", "TC-TAOFFICE-091",
        "TC-TAOFFICE-099", "TC-TAOFFICE-100", "TC-TAOFFICE-198", "TC-TAOFFICE-199", "TC-TAOFFICE-200",
    }:
        files["order-form.pdf"] = (TAOFFICE_ASSETS / "order-form.pdf").read_bytes()
        ctx.values["taoffice_pdf_form_sha"] = hashlib.sha256(files["order-form.pdf"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-074", "TC-TAOFFICE-092", "TC-UIC-DLG-pdf-password-browser", "TC-UIC-DLG-pdf-password-native"}:
        files["locked-order-form.pdf"] = (TAOFFICE_ASSETS / "locked-order-form.pdf").read_bytes()
        ctx.values["taoffice_locked_form_sha"] = hashlib.sha256(files["locked-order-form.pdf"]).hexdigest()
    if ctx.case_id == "TC-TAOFFICE-080":
        files["redaction-review.pdf"] = (TAOFFICE_ASSETS / "redaction-review.pdf").read_bytes()
        ctx.values["taoffice_redaction_sha"] = hashlib.sha256(files["redaction-review.pdf"]).hexdigest()
    if ctx.case_id in {
        "TC-TAOFFICE-021", "TC-TAOFFICE-022", "TC-TAOFFICE-061", "TC-TAOFFICE-062", "TC-TAOFFICE-066",
        "TC-TAOFFICE-067", "TC-TAOFFICE-101", "TC-TAOFFICE-102", "TC-TAOFFICE-103", "TC-TAOFFICE-104",
        "TC-TAOFFICE-111", "TC-TAOFFICE-112", "TC-TAOFFICE-113", "TC-TAOFFICE-114",
        "TC-TAOFFICE-124", "TC-TAOFFICE-125", "TC-TAOFFICE-163", "TC-TAOFFICE-164", "TC-TAOFFICE-183",
        "TC-TAOFFICE-201", "TC-TAOFFICE-202",
    }:
        files["planning-notes.docx"] = (TAOFFICE_ASSETS / "planning-notes.docx").read_bytes()
        files["damaged.docx"] = b"This is not a Word document."
        ctx.values["taoffice_word_sha"] = hashlib.sha256(files["planning-notes.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-062", "TC-TAOFFICE-124", "TC-TAOFFICE-183"}:
        files["planning-reading.docx"] = (TAOFFICE_ASSETS / "planning-reading.docx").read_bytes()
        ctx.values["taoffice_word_external_sha"] = hashlib.sha256(files["planning-reading.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-070", "TC-TAOFFICE-071"}:
        files["planning-textboxes.docx"] = (TAOFFICE_ASSETS / "planning-textboxes.docx").read_bytes()
        ctx.values["taoffice_word_box_sha"] = hashlib.sha256(files["planning-textboxes.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-118", "TC-TAOFFICE-119"}:
        files["planning-sections.docx"] = (TAOFFICE_ASSETS / "planning-sections.docx").read_bytes()
        ctx.values["taoffice_word_sections_sha"] = hashlib.sha256(files["planning-sections.docx"]).hexdigest()
        files["planning-pagination.docx"] = (TAOFFICE_ASSETS / "planning-pagination.docx").read_bytes()
        ctx.values["taoffice_word_pagination_sha"] = hashlib.sha256(files["planning-pagination.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-149", "TC-TAOFFICE-150"}:
        files["planning-reading.docx"] = (TAOFFICE_ASSETS / "planning-reading.docx").read_bytes()
        ctx.values["taoffice_word_reading_sha"] = hashlib.sha256(files["planning-reading.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-139", "TC-TAOFFICE-140"}:
        files["planning-parity.docx"] = (TAOFFICE_ASSETS / "planning-parity.docx").read_bytes()
        ctx.values["taoffice_word_parity_sha"] = hashlib.sha256(files["planning-parity.docx"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-053", "TC-TAOFFICE-054"}:
        for extension in ("doc", "odt", "rtf"):
            name = f"legacy-notes.{extension}"
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
            ctx.values[f"taoffice_word_{extension}_sha"] = hashlib.sha256(files[name]).hexdigest()
        files["legacy-damaged.rtf"] = b"This is not an RTF document."
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            bundle.writestr("archive-notes.rtf", files["legacy-notes.rtf"])
        files["legacy-readonly.zip"] = archive.getvalue()
    if ctx.case_id in {"TC-TAOFFICE-023", "TC-TAOFFICE-024"}:
        schedule = (TAOFFICE_ASSETS / "rollout.mppx").read_bytes()
        files["rollout.xml" if native else "rollout.mppx"] = schedule
        ctx.values["taoffice_project_sha"] = hashlib.sha256(schedule).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-025", "TC-TAOFFICE-026"}:
        files["rollout-replay.webm"] = (TAOFFICE_ASSETS / "rollout-replay.webm").read_bytes()
        ctx.values["taoffice_video_sha"] = hashlib.sha256(files["rollout-replay.webm"]).hexdigest()
        if native:
            files["rollout-large.webm"] = large_webm(files["rollout-replay.webm"])
            ctx.values["taoffice_large_video_sha"] = hashlib.sha256(files["rollout-large.webm"]).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-027", "TC-TAOFFICE-028"}:
        plan = (TAOFFICE_ASSETS / "shift-plan.mppx").read_bytes()
        files["shift-plan.mppx"] = plan
        if native:
            files["shift-plan.xml"] = plan
        else:
            external = (TAOFFICE_ASSETS / "rollout.mppx").read_bytes()
            files["external-plan.mppx"] = external
            ctx.values["taoffice_external_schedule_sha"] = hashlib.sha256(external).hexdigest()
        ctx.values["taoffice_schedule_sha"] = hashlib.sha256(plan).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-037", "TC-TAOFFICE-038"}:
        plan = (TAOFFICE_ASSETS / "shift-work.mppx").read_bytes()
        files["shift-work.xml" if native else "shift-work.mppx"] = plan
        ctx.values["taoffice_schedule_sha"] = hashlib.sha256(plan).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-029", "TC-TAOFFICE-030"} or ctx.case_id.startswith(
        "TC-UIC-DLG-project-excel-"
    ):
        plan = (TAOFFICE_ASSETS / "shift-plan.mppx").read_bytes()
        files["shift-plan.mppx"] = plan
        files["project-edited.xlsx"] = (TAOFFICE_ASSETS / "project-edited.xlsx").read_bytes()
        files["quarterly.xlsx"] = (TAOFFICE_ASSETS / "quarterly.xlsx").read_bytes()
        ctx.values["taoffice_schedule_sha"] = hashlib.sha256(plan).hexdigest()
        ctx.values["taoffice_edited_workbook_sha"] = hashlib.sha256(files["project-edited.xlsx"]).hexdigest()
        ctx.values["taoffice_edited_workbook_path"] = str(TAOFFICE_ASSETS / "project-edited.xlsx")
        ctx.values["taoffice_generic_workbook_path"] = str(TAOFFICE_ASSETS / "quarterly.xlsx")
    if ctx.case_id in {"TC-TAOFFICE-055", "TC-TAOFFICE-056"}:
        data = (TAOFFICE_ASSETS / "exchange-de.mpx").read_bytes()
        files["exchange-de.mpx"] = data
        files["damaged.mpx"] = b"MPX"
        ctx.values["taoffice_mpx_sha"] = hashlib.sha256(data).hexdigest()
        if native:
            note = b"71;Test Task Notes"
            offset = data.index(note) + len(note)
            # The note's ampersands expand to 35 MiB of XML during conversion.
            expanded = data[:offset] + b"&" * (7 << 20) + data[offset:]
            files["exchange-expanded.mpx"] = expanded
            ctx.values["taoffice_expanded_mpx_sha"] = hashlib.sha256(expanded).hexdigest()
        else:
            ctx.values["taoffice_mpx_preview"] = json.dumps({
                "hash": ctx.values["taoffice_mpx_sha"],
                "xml": (TAOFFICE_ASSETS / "exchange-preview.xml").read_text(encoding="utf-8"),
            })
    if ctx.case_id in {"TC-TAOFFICE-031", "TC-TAOFFICE-032"}:
        data = (TAOFFICE_ASSETS / "rollout-compatible.mkv").read_bytes()
        files["rollout-compatible.mkv"] = data
        ctx.values["taoffice_mkv_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-059", "TC-TAOFFICE-060"}:
        for extension in ("ppt", "odp"):
            name = f"legacy-review.{extension}"
            files[name] = (TAOFFICE_ASSETS / name).read_bytes()
            ctx.values[f"taoffice_legacy_{extension}_sha"] = hashlib.sha256(files[name]).hexdigest()
        files["legacy-damaged.ppt"] = b"This is not a PowerPoint document."
    if ctx.case_id in {"TC-TAOFFICE-039", "TC-TAOFFICE-040", "TC-TAOFFICE-068", "TC-TAOFFICE-069",
                       "TC-TAOFFICE-075", "TC-TAOFFICE-076", "TC-TAOFFICE-077", "TC-TAOFFICE-078",
                       "TC-TAOFFICE-083", "TC-TAOFFICE-084", "TC-TAOFFICE-085", "TC-TAOFFICE-086",
                       "TC-TAOFFICE-087", "TC-TAOFFICE-088", "TC-TAOFFICE-095", "TC-TAOFFICE-096",
                       "TC-TAOFFICE-141", "TC-TAOFFICE-142",
                       "TC-TAOFFICE-194", "TC-TAOFFICE-195",
                       "TC-TAOFFICE-196", "TC-TAOFFICE-197"}:
        data = (TAOFFICE_ASSETS / "ppt-review.pptx").read_bytes()
        files["ppt-review.pptx"] = data
        files["ppt-damaged.pptx"] = b"This is not a PowerPoint package."
        ctx.values["taoffice_ppt_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-095", "TC-TAOFFICE-096", "TC-TAOFFICE-196", "TC-TAOFFICE-197"}:
        picture = TAOFFICE_ASSETS / "ppt-insert-picture.png"
        files[picture.name] = picture.read_bytes()
        ctx.values["taoffice_ppt_picture_input"] = str(picture.resolve())
    if ctx.case_id in {"TC-TAOFFICE-081", "TC-TAOFFICE-082"}:
        name = "ppt-master-layout.pptx"
        data = (TAOFFICE_ASSETS / name).read_bytes()
        files[name] = data
        ctx.values["taoffice_master_ppt_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-041", "TC-TAOFFICE-042", "TC-TAOFFICE-057", "TC-TAOFFICE-058"}:
        for name, key in (("visio-routing.vsdx", "modern"), ("visio-legacy.vsd", "legacy")):
            asset = "visio-routing-office.vsdx" if key == "modern" else name
            data = (TAOFFICE_ASSETS / asset).read_bytes()
            files[name] = data
            ctx.values[f"taoffice_visio_{key}_sha"] = hashlib.sha256(data).hexdigest()
        files["visio-damaged.vsdx"] = b"This is not a Visio document."
    if ctx.case_id in {"TC-TAOFFICE-179", "TC-TAOFFICE-122", "TC-TAOFFICE-123", "TC-UIC-DLG-taoffice-drawio-save-as-browser",
                       "TC-UIC-DLG-taoffice-drawio-save-as-native"}:
        data = (TAOFFICE_ASSETS / "visio-editable.drawio").read_bytes()
        files["visio-editable.drawio"] = data
        files["visio-damaged.drawio"] = b"<mxfile><diagram>incomplete"
        ctx.values["taoffice_drawio_sha"] = hashlib.sha256(data).hexdigest()
        if ctx.case_id in {"TC-TAOFFICE-122", "TC-TAOFFICE-123"}:
            changed = data.replace(b'label="Routing intake"', b'label="Disk intake"')
            files["visio-conflict.drawio"] = data
            files["visio-external.drawio"] = changed
            ctx.values["taoffice_drawio_external_sha"] = hashlib.sha256(changed).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-120", "TC-TAOFFICE-121"}:
        for name, key in (("visio-glued-routing.vsdx", "glued"), ("visio-legacy.vsd", "legacy")):
            data = (TAOFFICE_ASSETS / name).read_bytes()
            files[name] = data
            ctx.values[f"taoffice_visio_{key}_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-043", "TC-TAOFFICE-044", "TC-TAOFFICE-045", "TC-TAOFFICE-046"}:
        for name, key in (("media-legacy.avi", "legacy"), ("media-edit.webm", "edit"),
                          ("media-legacy.flv", "legacy_flv"), ("media-legacy.wmv", "legacy_wmv"), ("media-legacy.rm", "legacy_rm")):
            data = (TAOFFICE_ASSETS / name).read_bytes()
            files[name] = data
            ctx.values[f"taoffice_{key}_media_sha"] = hashlib.sha256(data).hexdigest()
    if ctx.case_id in {"TC-TAOFFICE-047", "TC-TAOFFICE-048"}:
        for name, key in (("heif-quadrants.heic", "heic"), ("image-sample.psd", "psd"),
                          ("image-sample.dng", "dng"), ("image-no-preview.dng", "no_preview")):
            data = (TAOFFICE_ASSETS / name).read_bytes()
            files[name] = data
            ctx.values[f"taoffice_image_{key}_sha"] = hashlib.sha256(data).hexdigest()
        files["image-damaged.heic"] = b"This is not a HEIC image."
        oversized = bytearray(files["heif-quadrants.heic"])
        width_offset = oversized.index(b"ispe") + 8
        oversized[width_offset:width_offset + 4] = (9000).to_bytes(4, "big")
        files["image-oversized.heic"] = bytes(oversized)
    if native:
        for relative, data in files.items():
            destination = Path(root) / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(data)
        (Path(root) / "large.txt").write_bytes(b"Large file read-only\n" * 300_000)
    else:
        platform_workspace_root.browser_eval(ctx.page, """async ({root, files}) => {
          const vfs = await import('/src/stubs/localVfs.ts');
          await vfs.vfsMkdir(root);
          for (const dir of ['assets', 'src']) await vfs.vfsMkdir(root + '/' + dir);
          for (const [relative, bytes] of Object.entries(files)) await vfs.vfsWriteBytes(root + '/' + relative, new Uint8Array(bytes).buffer);
          await vfs.vfsWriteText(root + '/large.txt', 'Large file read-only\\n'.repeat(300000));
        }""", {"root": root, "files": {name: list(data) for name, data in files.items()}})
        if ctx.case_id == "TC-TAOFFICE-051":
            ctx.page.evaluate("""async path => {
              const { armArchiveCheckpointPause } = await import('/src/stubs/archiveExtraction.ts');
              armArchiveCheckpointPause(path);
            }""", root + "/transfer.zip")
    ctx.values.update({
        "file_open_root": root, "file_open_workspace": workspace(root),
        "file_open_saved_sha": hashlib.sha256(SAVED.encode()).hexdigest(),
        "file_open_draft_large_sha": hashlib.sha256(DRAFT_LARGE.encode()).hexdigest(),
        "file_open_original_sha": hashlib.sha256(TEXT.encode()).hexdigest(),
        "file_open_svg_original_sha": hashlib.sha256(SVG.encode()).hexdigest(),
        "file_open_svg_saved_sha": hashlib.sha256(SVG_SAVED.encode()).hexdigest(),
        "file_open_markdown_sha": hashlib.sha256(MARKDOWN.encode()).hexdigest(),
        "file_open_table_sha": hashlib.sha256(MARKDOWN_TABLE.encode()).hexdigest(),
        "file_open_png_sha": hashlib.sha256(files["assets/pixel.png"]).hexdigest(),
        "file_open_html_sha": hashlib.sha256(files["report.html"]).hexdigest(),
        "file_open_html_saved_sha": hashlib.sha256(HTML_SAVED.encode()).hexdigest(),
        "file_open_html_close_saved_sha": hashlib.sha256(HTML_CLOSE_SAVED.encode()).hexdigest(),
        "file_open_next_sha": hashlib.sha256(b"<!doctype html><h1>Next local page</h1>").hexdigest(),
        "file_open_batch_sha": hashlib.sha256(b"<!doctype html><html><body><h1>Batch local HTML</h1></body></html>").hexdigest(),
    })
    ctx.case_dir.mkdir(parents=True, exist_ok=True)
    (ctx.case_dir / "file-open-fixture.json").write_text(json.dumps({
        "schema": "qa.file-open-fixture.v1", "mode": "native" if native else "browser", "root": root,
        "files": {name: hashlib.sha256(data).hexdigest() for name, data in files.items()},
        "boundary": "Browser VFS bytes only; native independent host bytes. All runtime evidence unrun until an actual case receipt.",
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if ctx.case_id == "TC-BROWSER-008":
        # A real saved proxy endpoint must never be another program's port.
        # Binding without listen keeps it unreachable for the whole case.
        inactive = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            inactive.bind(("127.0.0.1", 0))
            ctx.values["file_open_inactive_port"] = str(inactive.getsockname()[1])
            ctx.file_open_inactive_proxy = inactive
        except BaseException:
            inactive.close()
            raise


MAIL_REPORT_CASE = "TC-BV2-OFFLINE-MAIL-001"
MAIL_REPORT = (b'<!doctype html>\r\n<meta charset="utf-8">\r\n'
               b'<h1>Read-only IMAP report</h1>\r\n<p>Attachment source only.</p>\r\n')


def setup_mail(ctx: Any) -> None:
    mail_server.setup(ctx)
    native = (ctx.cfg.get("app") or {}).get("mode") == "native"
    ctx.values["file_open_mail_subject"] = "Account-level AI policy"
    ctx.values["file_open_mail_text"] = MAIL_TEXT
    pop3_attachment = ctx.case_id in {"TC-MAIL-POP3-01", "TC-MODULES-076"}
    if pop3_attachment and native and ctx.case_id == "TC-MODULES-076":
        # Keep the original mailbox fixture while adding a stable MIME part.
        ctx.values["file_open_mail_target"] = (Path(ctx.case_dir).resolve() / "pop3-policy.txt").as_posix()
        ctx.values["file_open_mail_sha256"] = hashlib.sha256(MAIL_TEXT.encode()).hexdigest()
    if not native:
        return
    from .. import mail_fake_server
    server = mail_fake_server.ACTIVE
    if server is None:
        raise RuntimeError("file_open_mail requires the local fake mail server")
    signed_mail = ctx.case_id == "TC-MODULES-059"
    with server.state.lock:
        if not signed_mail and not pop3_attachment:
            for folder in server.state.folders.values():
                folder.messages.clear()
        raw = ("From: QA <qa@example.com>\r\nTo: reader@example.com\r\nSubject: Account-level AI policy\r\n"
               "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=file-open\r\n\r\n"
               "--file-open\r\nContent-Type: text/plain\r\n\r\nRead-only attachment fixture\r\n"
               "--file-open\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Disposition: attachment; filename=policy.txt\r\n"
               "Content-Transfer-Encoding: base64\r\n\r\n").encode() + base64.b64encode(MAIL_TEXT.encode())
        if ctx.case_id == MAIL_REPORT_CASE:
            ctx.values["file_open_mail_report_sha"] = hashlib.sha256(MAIL_REPORT).hexdigest()
            raw += (b"\r\n--file-open\r\nContent-Type: text/html; charset=utf-8\r\n"
                    b"Content-Disposition: attachment; filename=report.htm\r\n"
                    b"Content-Transfer-Encoding: base64\r\n\r\n" + base64.b64encode(MAIL_REPORT))
        server.state.append_raw("Archive" if signed_mail else "INBOX", raw + b"\r\n--file-open--\r\n", [])


def teardown(ctx: Any) -> None:
    inactive = getattr(ctx, "file_open_inactive_proxy", None)
    if inactive is not None:
        inactive.close()
        ctx.file_open_inactive_proxy = None
    platform_workspace_root.teardown(ctx)
