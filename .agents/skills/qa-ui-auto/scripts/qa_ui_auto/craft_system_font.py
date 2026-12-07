"""Read actual missing-font decisions from an opened signed Office editor."""
import base64
import json
from pathlib import Path
import re
import subprocess
import time

from .fixtures.craft_system_font import IMPLICIT_TEXT, MISSING
from .office_frame_input import frame
from .steps import StepError

SELECTOR = '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"] iframe'


def verify(ctx, app):
    if app not in {"wordcraft", "deckcraft", "deckcraft-reopen", "wordcraft-implicit", "wordcraft-local-sample", "gridcraft", "pdfcraft"}:
        raise StepError("Expected Word, Excel, PowerPoint, or PDF")
    if getattr(ctx, "dry_run", False):
        return "dry-run installed Chinese font check"
    implicit = app.startswith("wordcraft-")
    local = app == "wordcraft-local-sample"
    family = ctx.fixture_context.values.get("office_installed_family")
    bold_family = ctx.fixture_context.values.get("office_installed_bold_family")
    session = ctx.session
    # The first navigated editor starts a new timing origin. Read it before the
    # independent query below, which reimports the tiny Deck sample in memory.
    selector = '[data-testid="taoffice-craft"]:not([inert]) iframe' if app == "pdfcraft" else SELECTOR
    with frame(session, selector):
        age = session.execute("return performance.now()")
        loaded = session.execute("""return performance.getEntriesByName('taoffice-document-font', 'mark')
            .map(({ detail, startTime }) => ({ family: detail.family, style: detail.style, ms: startTime }));""")
        prefetched = session.execute("""return performance.getEntriesByName('taoffice-document-font-prefetch', 'mark')
            .map(({ detail, startTime }) => ({ family: detail.family, style: detail.style, ms: startTime }));""")
        if implicit:
            query = """Promise.all([
                window.wordcraft.execute("font.missing", {}),
                window.wordcraft.request("ui.render", {page: 1, scale: 2}),
            ]).then(([state, render]) => ({rows: state.missing, png: render.png}))"""
        elif app == "wordcraft":
            query = """window.wordcraft.execute("font.missing", {}).then(state =>
                state.missing.map(row => row.font))"""
        elif app == "gridcraft":
            query = """window.gridcraft.execute("taoffice.fontReport", {})"""
        elif app == "pdfcraft":
            query = """window.pdfcraft.request("taoffice.fontReport", {})"""
        else:
            path = Path(ctx.fixture_context.values["file_open_root"]) / "system-font.pptx"
            doc = base64.b64encode(path.read_bytes()).decode("ascii")
            query = ('window.deckcraft.execute("file.openBytes", {name:"font-check.pptx",data:'
                     + json.dumps(doc) + '}).then(state => state.missingFonts)')
        session.execute("window.__qaMissingFaces = null; (" + query + """).then(
            missing => window.__qaMissingFaces = {missing}, err => window.__qaMissingFaces = {error: String(err)});
            return true;""")
        deadline = time.monotonic()+15
        while time.monotonic() < deadline:
            result = session.execute("return window.__qaMissingFaces")
            if result:
                break
            time.sleep(0.1)
        else:
            raise StepError("Timed out querying the active editor font database")
    if implicit:
        info = result.get("missing", {})
        png = info.pop("png", None)
        folder = Path(ctx.case_dir)
        (folder / "implicit-font-families.json").write_text(json.dumps(info, ensure_ascii=False, indent=2), encoding="utf-8")
        if not png:
            raise StepError(f"The active Word document did not render: {result}")
        page = folder / "implicit-font-page.png"
        page.write_bytes(base64.b64decode(png))
        text = subprocess.check_output(["tesseract", str(page), "stdout", "-l", "chi_sim", "--psm", "11"],
                                       text=True, encoding="utf-8", timeout=30)
        text = re.sub(r"\s+", "", text)
        rows = info.get("rows", [])
        if (any(row["font"] == "Aptos" for row in rows)
                or not (re.search(r"[\u3400-\u9fff]{4}", text) if local else IMPLICIT_TEXT in text)):
            raise StepError(f"The Word page did not render its inherited Chinese text and theme font: {rows}")
        return "Read Chinese text from the rendered Word page and verified the inherited body family."
    if app == "gridcraft":
        report = result.get("missing", {})
        evidence = {"editor": "gridcraft", "installed": family, "boldFamily": bold_family,
                    "missingControl": MISSING, "loadedFaces": loaded, "prefetchedFaces": prefetched,
                    "editorAgeAtReadyObservationMs": age, "report": report}
        (Path(ctx.case_dir) / "gridcraft-font-families.json").write_text(json.dumps(evidence, ensure_ascii=False, indent=2), encoding="utf-8")
        missing = report.get("missing", []) if isinstance(report, dict) else []
        installed_list = report.get("installed", []) if isinstance(report, dict) else []
        if not isinstance(missing, list) or MISSING not in missing or family not in installed_list:
            raise StepError(f"Opened workbook did not distinguish installed and missing fonts: {evidence}")
        if not any(face["family"] == bold_family and face["style"] == "bold" for face in loaded):
            raise StepError(f"The signed Excel editor did not load the installed bold face: {evidence}")
        if not 1 <= len(prefetched) <= 4:
            raise StepError(f"Expected one to four font requests before the Excel engine became ready: {evidence}")
        return f"Opened a workbook using {family} and the system bold face of {bold_family}. The missing control was reported."
    if app == "pdfcraft":
        report = result.get("missing", {})
        evidence = {"editor": "pdfcraft", "loadedFaces": loaded, "editorAgeAtReadyObservationMs": age, "report": report}
        (Path(ctx.case_dir) / "pdfcraft-font-families.json").write_text(json.dumps(evidence, ensure_ascii=False, indent=2), encoding="utf-8")
        fonts_list = report.get("fonts", []) if isinstance(report, dict) else []
        missing = report.get("missing", []) if isinstance(report, dict) else []
        simsun = next((row for row in fonts_list if row.get("name") == "SimSun"), None)
        absent = next((row for row in fonts_list if row.get("name") == "TaomniQAAbsentFamily"), None)
        if not simsun or not simsun.get("hostResolved") or not loaded:
            raise StepError(f"Opened PDF did not resolve its unembedded CJK font through the host font channel: {evidence}")
        if not absent or absent.get("hostResolved") or "TaomniQAAbsentFamily" not in missing:
            raise StepError(f"Opened PDF did not report the absent control font as missing: {evidence}")
        return f"Opened a PDF resolving SimSun via host face {simsun.get('substitute')} while keeping the absent control missing."
    reopened = app == "deckcraft-reopen"
    evidence = {"editor": "deckcraft" if reopened else app, "reopened": reopened, "installed": family,
                "boldFamily": bold_family, "missingControl": MISSING, "loadedFaces": loaded, "prefetchedFaces": prefetched,
                "editorAgeAtReadyObservationMs": age, "result": result}
    name = "reopened-document-font-families.json" if reopened else "document-font-families.json"
    (Path(ctx.case_dir) / name).write_text(json.dumps(evidence, ensure_ascii=False, indent=2), encoding="utf-8")
    names = result.get("missing", [])
    if not isinstance(names, list) or MISSING not in names or family in names:
        raise StepError(f"Opened document did not distinguish installed and missing fonts: {evidence}")
    if not any(face["family"] == bold_family and face["style"] == "bold" for face in loaded):
        raise StepError(f"The signed editor did not load the installed bold face: {evidence}")
    if not 1 <= len(prefetched) <= 4:
        raise StepError(f"Expected one to four font requests before the engine became ready: {evidence}")
    return f"Opened a document using {family} and the system bold face of {bold_family}. The missing control was reported."
