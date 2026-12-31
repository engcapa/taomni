"""Only the selected, repository-owned sample can replace its QA chooser."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
from typing import NamedTuple

from . import agent_file_pair

CASE = "TC-AGENT-169"
DIGEST = "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f"
WORD_CASE = "TC-AGENT-218"
WORD_DIGEST = "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8"
CSV_CASE = "TC-AGENT-316"
CSV_DIGEST = "d64a26c93c0365048e5631c33e894af2b919407ffb4d9f92c5fa079ce5d05a7d"
# Encode explicit CRLF and a single leading UTF-8 BOM on every platform.
CSV_DATA = (
    '\ufeffRegion,Plan,Count,Flag\r\n'
    'North,"Red, blue\r\nPlum",07,\r\n'
    'South,"Say ""Hi""",南方,OK\r\n'
    'West,Orchard,43,Beta\r\n'
).encode("utf-8")


class Sample(NamedTuple):
    folder: str
    filename: str
    size: int
    digest: str
    key: str


SAMPLES = {
    CASE: Sample("agent-owner-workbook", "quarterly.xlsx", 7115, DIGEST, "agent_workbook_digest"),
    WORD_CASE: Sample("agent-owner-word-table", "planning-notes.docx", 37997, WORD_DIGEST, "agent_word_table_digest"),
    CSV_CASE: Sample("agent-owner-csv", "orchard.csv", 108, CSV_DIGEST, "agent_csv_digest"),
}


def setup(ctx):
    if ctx.case_id == agent_file_pair.CASE:
        return agent_file_pair.setup(ctx)
    sample = SAMPLES.get(ctx.case_id)
    if not sample:
        raise RuntimeError(f"The private file fixture belongs to {CASE}, {WORD_CASE} and {CSV_CASE}")
    if ctx.case_id == CSV_CASE:
        data = CSV_DATA
    else:
        source = Path(__file__).resolve().parents[6] / "qa-ui-auto-tests/fixtures/taoffice" / sample.filename
        data = source.read_bytes()
    if len(data) != sample.size or hashlib.sha256(data).hexdigest() != sample.digest:
        raise RuntimeError("Unexpected private file fixture")
    ctx.values[sample.key] = sample.digest
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        return
    from native_build import QA_APP_ID
    from tauri_webdriver import native_isolation_env

    isolation = native_isolation_env(Path(ctx.report_root))
    cache = (Path(isolation["NEWMOB_CACHE_DIR"]) / QA_APP_ID
             if "NEWMOB_CACHE_DIR" in isolation else Path(isolation["XDG_CACHE_HOME"]))
    folder = cache / sample.folder
    folder.mkdir(mode=0o700, parents=True, exist_ok=False)
    if folder.resolve() != folder:
        raise RuntimeError("Unexpected redirected private fixture directory")
    started_folder = folder.stat()
    path = folder / sample.filename
    flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(path, flags, 0o600), "wb") as f:
        f.write(data)
    ctx.agent_workbook_file = (path, path.stat(), sample, started_folder)


def teardown(ctx):
    if getattr(ctx, "agent_file_pair", None) is not None:
        return agent_file_pair.teardown(ctx)
    item = getattr(ctx, "agent_workbook_file", None)
    if not item:
        return
    path, started, sample, started_folder = item
    if (SAMPLES.get(ctx.case_id) != sample or path.is_symlink() or path.parent.is_symlink()
            or path.resolve() != path or not os.path.samestat(path.parent.stat(), started_folder)
            or list(path.parent.iterdir()) != [path]
            or not os.path.samestat(path.stat(), started) or path.stat().st_nlink != 1
            or path.stat().st_size != sample.size or hashlib.sha256(path.read_bytes()).hexdigest() != sample.digest):
        raise RuntimeError("The original private file did not survive unchanged")
    path.unlink()
    path.parent.rmdir()
    del ctx.agent_workbook_file
