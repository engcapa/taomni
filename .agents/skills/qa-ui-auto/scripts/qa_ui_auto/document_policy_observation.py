"""Native evidence for the fixed standalone validation and mixed restore workflow."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path

from .document_policy_evidence import LEGACY, MISSING, check_policy, checked_file, database, names, profile_generation
from .fixtures.backup_policy import isolated_data_root
from .module_restore_observation import require_clean
from .module_retained_observation import ordinary
from .steps import StepError

PHASES = ("before", "before-replace", "cancelled", "restored", "previewed")
RESTORED = (1, 1, 19, 1, "plugin", "migrated", 0)


def observe(profile: Path, restored: bool) -> dict:
    current = profile_generation(profile)
    for relative in ("browser/identities", "browser/private", "browser/private-sessions",
                     "plugins/tao-browser"):
        if os.path.lexists(profile / relative):
            raise StepError("A restore provisioned an online identity or module")
    with database(profile / "taomni.db") as db:
        tables = names(db)
        check_policy(db, current, committed=RESTORED if restored else None,
                     marker=None if restored else MISSING)
        if ("qa_restore_marker" in tables) != restored:
            raise StepError("Unrelated data did not follow the restored profile generation")
        if restored and db.execute("SELECT value FROM main.qa_restore_marker LIMIT 2").fetchall() != [
            ("mixed-restore-data",)
        ]:
            raise StepError("The unrelated archived row was lost or changed")
        if tables.intersection(LEGACY) != (set(LEGACY) if restored else set()):
            raise StepError("Core created retired tables or lost the original archive schema")
        if restored:
            for table, subject in zip(LEGACY, ("preference", "bookmark", "download choice")):
                if db.execute(f"SELECT 1 FROM main.{table} LIMIT 1").fetchone():
                    raise StepError(f"The mixed archive restored a raw Browser {subject}")
    return {"generation": current, "revision": 19 if restored else None,
            "retainedConfig": restored, "browserImport": False,
            "legacyTables": len(LEGACY) if restored else 0, "legacyRows": 0,
            "stagedEvidence": not restored}


def _digest(path):
    checked_file(path, 2 * 1024 * 1024)
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _check_inventory(profile: Path, values: dict, phase: str):
    backups = profile / "backups"
    replaced = phase not in ("before", "before-replace")
    for name in ("mixed", "history", "damaged", "review"):
        key = name + "_sha"
        if name == "review":
            key = "review_replacement_sha" if replaced else "mixed_sha"
        if _digest(backups / f"browser-{name}.taobak") != values.get(key):
            raise StepError(f"The case-owned {name} archive changed")
    incoming = backups / ".review-replacement.zip"
    if replaced:
        if os.path.lexists(incoming):
            raise StepError("The identity-only replacement has not been consumed")
    elif _digest(incoming) != values.get("review_replacement_sha"):
        raise StepError("The identity-only input changed")
    restored = phase in ("restored", "previewed")
    if _digest(profile / "tunnels.json") != values.get("restored_sha" if restored else "earlier_sha"):
        raise StepError("Unexpected configuration during restore")
    safety = backups / "pre_restore_safety_copy" / "tunnels.json"
    if restored:
        if _digest(safety) != values.get("earlier_sha"):
            raise StepError("Unexpected restore safety copy")
    elif os.path.lexists(safety.parent):
        raise StepError("Validation or cancellation created a restore safety directory")


def _record(ctx, owner, profile, phase):
    folder = Path(ctx.case_dir).absolute()
    if folder != Path(owner.case_dir).absolute() or folder.resolve(strict=True) != folder:
        raise StepError("Unexpected mixed restore evidence directory")
    log = folder / "core-document-restore.jsonl"
    prior = getattr(owner, "document_restore_receipts", [])
    if tuple(row["phase"] for row in prior) != PHASES[:PHASES.index(phase)]:
        raise StepError("Document policy observations must follow the actual restore sequence")
    if prior:
        checked_file(log, 64 * 1024)
        expected = "".join(json.dumps(row, sort_keys=True) + "\n" for row in prior)
        if log.read_text(encoding="utf-8") != expected:
            raise StepError("Earlier document policy evidence changed")
    elif os.path.lexists(log):
        raise StepError("Cannot reuse a document policy observation file")
    _check_inventory(profile, owner.values, phase)
    receipt = observe(profile, phase in ("restored", "previewed"))
    session = getattr(ctx.session, "session_id", None)
    if not session or (phase != "restored" and prior and session != owner.document_restore_session):
        raise StepError("A non-restoring operation unexpectedly replaced the application session")
    if prior:
        changed = receipt["generation"] != prior[-1]["generation"]
        if changed != (phase == "restored"):
            raise StepError("Only the automatic restore may advance this profile generation")
    row = {"phase": phase, **receipt, "standaloneReview": phase == "cancelled"}
    with log.open("a" if prior else "x", encoding="utf-8") as output:
        output.write(json.dumps(row, sort_keys=True) + "\n")
    owner.document_restore_session = session
    owner.document_restore_receipts = [*prior, row]
    return f"Core policy checked at {phase} with revision {receipt['revision']}"


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if (getattr(owner, "case_id", None) != "TC-BV2-006" or phase not in PHASES
            or phase == "before-replace" or "mixed_sha" not in getattr(owner, "values", {})):
        raise StepError("Document policy evidence requires the isolated mixed restore case")
    return _record(ctx, owner, isolated_data_root(owner), phase)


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
    # Keep the cancellation observation before changing any bytes. A later
    # dismissal of the standalone verification must still match this session.
    _record(ctx, owner, profile, "before-replace")
    incoming.replace(review)
    return "Replaced only the separately reviewed QA copy with an identity-only archive"
