"""Native evidence for the fixed mixed Browser archive and its Core policy."""
from __future__ import annotations

from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3

from .fixtures.backup_policy import isolated_data_root
from .module_restore_observation import generation, require_clean
from .module_retained_observation import ordinary
from .steps import StepError

PHASES = ("before", "cancelled", "restored", "previewed")


def observe(profile: Path, restored: bool) -> dict:
    require_clean(profile)
    for name in (".browser-restore-v1.json", ".browser-restore-plan-v1.json"):
        if (profile / name).exists() or (profile / name).is_symlink():
            raise StepError("A mixed archive published a Browser import marker")
    path = profile / "taomni.db"
    ordinary(path)
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        db.executescript("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN;")
        if db.execute("PRAGMA quick_check").fetchone() != ("ok",):
            raise StepError("Core database failed SQLite integrity checks")
        tables = {name for schema, name, kind, *_ in db.execute("PRAGMA table_list")
                  if schema == "main" and kind == "table"}
        if "core_document_preferences" not in tables:
            raise StepError("Core policy singleton has no persistent table")
        policy = db.execute("SELECT id,schema_version,revision,scripts,link_target,migration,link_warning "
                            "FROM main.core_document_preferences LIMIT 2").fetchall()
        if policy != ([(1, 1, 19, 1, "plugin", "migrated", 0)] if restored else []):
            raise StepError("Core document preference changed or appeared in the wrong generation")
        if ("qa_restore_marker" in tables) != restored:
            raise StepError("Unrelated data did not follow the restored profile generation")
        if restored and db.execute("SELECT value FROM main.qa_restore_marker LIMIT 2").fetchall() != [
            ("mixed-restore-data",)
        ]:
            raise StepError("The unrelated archived row was lost or changed")
        if "browser_bookmarks" in tables and db.execute(
            "SELECT 1 FROM main.browser_bookmarks WHERE id='archive-only' OR url='https://old.example/'"
        ).fetchone():
            raise StepError("The mixed archive restored a raw Browser bookmark")
    return {"generation": generation(profile), "revision": 19 if restored else None,
            "retainedConfig": restored, "browserImport": False}


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if (getattr(owner, "case_id", None) != "TC-BV2-006" or phase not in PHASES
            or "mixed_sha" not in getattr(owner, "values", {})):
        raise StepError("Document policy evidence requires the isolated mixed restore case")
    profile = isolated_data_root(owner)
    archive = profile / "backups" / "browser-mixed.taobak"
    ordinary(archive)
    if archive.stat().st_size > 2 * 1024 * 1024 or hashlib.sha256(archive.read_bytes()).hexdigest() != owner.values["mixed_sha"]:
        raise StepError("The case-owned mixed archive changed")
    folder = Path(ctx.case_dir).resolve(strict=True)
    if folder != Path(owner.case_dir).resolve(strict=True):
        raise StepError("Unexpected mixed restore evidence directory")
    log = folder / "core-document-restore.jsonl"
    if log.is_symlink():
        raise StepError("Cannot reuse a linked observation file")
    prior = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()] if log.exists() else []
    if tuple(row.get("phase") for row in prior) != PHASES[:PHASES.index(phase)]:
        raise StepError("Document policy observations must follow the actual restore sequence")
    receipt = observe(profile, phase in ("restored", "previewed"))
    if prior:
        changed = receipt["generation"] != prior[-1]["generation"]
        if changed != (phase == "restored"):
            raise StepError("Only the automatic restore may advance this profile generation")
    with log.open("a", encoding="utf-8") as output:
        output.write(json.dumps({"phase": phase, **receipt}, sort_keys=True) + "\n")
    return f"Core policy checked at {phase} with revision {receipt['revision']}"


def replace_review_copy(ctx, args):
    """Replace a reviewed mixed QA copy with a different valid identity-only ZIP."""
    owner = getattr(ctx, "fixture_context", None)
    if (getattr(owner, "case_id", None) != "TC-BV2-006" or args is not None
            or not {"mixed_sha", "review_replacement_sha"}.issubset(getattr(owner, "values", {}))):
        raise StepError("The review race requires the isolated mixed restore fixture")
    profile = isolated_data_root(owner)
    require_clean(profile)
    review = profile / "backups" / "browser-review.taobak"
    incoming = review.with_name(".review-replacement.zip")
    for path, key in [(review, "mixed_sha"), (incoming, "review_replacement_sha")]:
        ordinary(path)
        if (path.stat().st_nlink != 1 or path.stat().st_size > 2 * 1024 * 1024
                or hashlib.sha256(path.read_bytes()).hexdigest() != owner.values[key]):
            raise StepError("The case-owned review input changed")
    displayed = ctx.session.execute("""
        const dialog = document.querySelector('[data-testid="backup-restore-dialog"]');
        const name = dialog?.querySelector('[data-testid="backup-restore-name"]');
        const files = dialog?.querySelector('[data-testid="backup-restore-files"]');
        const confirm = dialog?.querySelector('[data-testid="backup-restore-confirm"]');
        return dialog?.open === true && name?.value === 'browser-review.taobak' && confirm?.disabled === false &&
          files?.textContent.includes('browser/portable-v1.json') &&
          files?.textContent.includes('databases/taomni.db');
    """)
    if displayed is not True:
        raise StepError("The reviewed mutable copy must be visible and ready to confirm")
    incoming.replace(review)
    return "Replaced only the separately reviewed QA copy with an identity-only archive"
