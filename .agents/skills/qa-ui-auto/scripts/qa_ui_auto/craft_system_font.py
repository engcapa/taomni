"""Read actual missing-font decisions from an opened signed Office editor."""
import base64
import json
from pathlib import Path
import time

from .fixtures.craft_system_font import MISSING
from .office_frame_input import frame
from .steps import StepError

SELECTOR = '[data-testid="taoffice-craft"] iframe'


def verify(ctx, app):
    if app not in {"wordcraft", "deckcraft"}:
        raise StepError("Expected Word or PowerPoint")
    if getattr(ctx, "dry_run", False):
        return "dry-run installed Chinese font check"
    family = ctx.fixture_context.values["office_installed_family"]
    session = ctx.session
    # The first navigated editor starts a new timing origin. Read it before the
    # independent query below, which reimports the tiny Deck sample in memory.
    with frame(session, SELECTOR):
        age = session.execute("return performance.now()")
        if app == "wordcraft":
            query = """window.wordcraft.execute("font.missing", {}).then(state =>
                state.missing.map(row => row.font))"""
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
    evidence = {"editor": app, "installed": family, "missingControl": MISSING,
                "editorAgeAtReadyObservationMs": age, "result": result}
    (Path(ctx.case_dir)/"document-font-families.json").write_text(json.dumps(evidence, ensure_ascii=False, indent=2), encoding="utf-8")
    names = result.get("missing", [])
    if not isinstance(names, list) or MISSING not in names or family in names:
        raise StepError(f"Opened document did not distinguish installed and missing fonts: {evidence}")
    return f"Opened a document using {family}. The editor reported the missing control family."
