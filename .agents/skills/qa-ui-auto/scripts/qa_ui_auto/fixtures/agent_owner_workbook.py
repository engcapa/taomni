"""An isolated chooser substitution for one source-controlled workbook."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path

CASE = "TC-AGENT-169"
DIGEST = "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f"


def setup(ctx):
    if ctx.case_id != CASE:
        raise RuntimeError("The private workbook fixture belongs to TC-AGENT-169")
    source = Path(__file__).resolve().parents[6] / "qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx"
    data = source.read_bytes()
    if len(data) != 7115 or hashlib.sha256(data).hexdigest() != DIGEST:
        raise RuntimeError("Unexpected quarterly workbook")
    ctx.values["agent_workbook_digest"] = DIGEST
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        return
    from native_build import QA_APP_ID
    from tauri_webdriver import native_isolation_env

    isolation = native_isolation_env(Path(ctx.report_root))
    cache = (Path(isolation["NEWMOB_CACHE_DIR"]) / QA_APP_ID
             if "NEWMOB_CACHE_DIR" in isolation else Path(isolation["XDG_CACHE_HOME"]))
    folder = cache / "agent-owner-workbook"
    folder.mkdir(mode=0o700, parents=True, exist_ok=False)
    path = folder / "quarterly.xlsx"
    flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(path, flags, 0o600), "wb") as f:
        f.write(data)
    ctx.agent_workbook_file = (path, path.stat())


def teardown(ctx):
    item = getattr(ctx, "agent_workbook_file", None)
    if not item:
        return
    path, started = item
    if (path.is_symlink() or path.parent.is_symlink() or not os.path.samestat(path.stat(), started)
            or path.stat().st_nlink != 1 or path.stat().st_size != 7115
            or hashlib.sha256(path.read_bytes()).hexdigest() != DIGEST):
        raise RuntimeError("The original private workbook did not survive unchanged")
    path.unlink()
    path.parent.rmdir()
