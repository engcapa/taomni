"""Read-only disk evidence for the dedicated Core document upgrade and restore cases.

All queries are fixed here. Only row counts, preference choices and digests may
enter a receipt, never an identity key, full network settings or an archive path.
"""
from __future__ import annotations

from contextlib import closing, contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3

from .module_restore_observation import generation, require_clean
from .module_retained_observation import ordinary
from .steps import StepError

LEGACY = ("browser_preferences", "browser_bookmarks", "browser_download_display")
CORE = ("core_document_preferences", "core_document_upgrade_input",
        "core_document_script_choice", "core_document_link_choice")
POLICY = ("SELECT id,schema_version,revision,scripts,link_target,migration,link_warning "
          "FROM main.core_document_preferences LIMIT 2")
MISSING = {"kind": "missing"}
NONE = {"kind": "value", "value": {"kind": "none"}}


def checked_file(path: Path, limit: int):
    ordinary(path)
    meta = path.stat()
    if meta.st_nlink != 1 or not 0 < meta.st_size <= limit:
        raise StepError("Unexpected file size or linked document evidence")
    return meta


def profile_generation(root: Path) -> str:
    require_clean(root)
    checked_file(root / ".profile-state.json", 16 * 1024)
    for name in (".browser-restore-v1.json", ".browser-restore-plan-v1.json"):
        if os.path.lexists(root / name):
            raise StepError("A profile operation published a Browser import marker")
    return generation(root)


@contextmanager
def database(path: Path, *, historical=False):
    """Never open a legacy identity file through SQLite or create a sidecar."""
    first = checked_file(path, 64 * 1024 * 1024)
    for suffix in ("-shm", "-wal", "-journal"):
        companion = path.with_name(path.name + suffix)
        if os.path.lexists(companion):
            if historical:
                raise StepError("Historical settings have an unexpected sidecar")
            ordinary(companion)
            if companion.stat().st_nlink != 1:
                raise StepError("Linked SQLite sidecar")
    try:
        if historical:
            raw = path.read_bytes()
            if raw[18:20] != b"\x01\x01":
                raise StepError("Historical settings are not a closed rollback database")
            connection = sqlite3.connect(":memory:")
        else:
            connection = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True, timeout=5)
        with closing(connection) as db:
            if historical:
                db.deserialize(raw)
            db.executescript("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN;")
            if db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
                raise StepError("Document database failed integrity checks")
            yield db
        last = checked_file(path, 64 * 1024 * 1024)
        if first.st_ino != last.st_ino or first.st_dev != last.st_dev:
            raise StepError("Document database changed during observation")
        if historical and (raw != path.read_bytes() or first.st_mtime_ns != last.st_mtime_ns):
            raise StepError("Historical settings changed during observation")
    except sqlite3.Error as error:
        raise StepError("Document database observation failed") from error


def names(db):
    return {name for schema, name, kind, *_ in db.execute("PRAGMA table_list")
            if schema == "main" and kind == "table"}


def _unique(pairs):
    output = dict(pairs)
    if len(output) != len(pairs):
        raise StepError("Duplicate document evidence field")
    return output


def check_policy(db, current: str, *, committed=None, marker=None):
    """Verify consumed, staged or absent input alongside the exact singleton."""
    if not set(CORE).issubset(names(db)):
        raise StepError("Missing Core policy storage")
    rows = db.execute(POLICY).fetchall()
    if rows != ([] if committed is None else [committed]):
        raise StepError("Core document preference changed or appeared in the wrong generation")
    for table in CORE[2:]:
        if db.execute(f"SELECT 1 FROM main.{table} LIMIT 1").fetchone():
            raise StepError("An unexpected pending document choice was retained")
    staged = db.execute(
        "SELECT id,generation,CASE WHEN length(CAST(payload AS BLOB))<=1024 THEN payload END "
        "FROM main.core_document_upgrade_input LIMIT 2"
    ).fetchall()
    if marker is None:
        if staged:
            raise StepError("A completed migration retained pending evidence")
        return
    if len(staged) != 1 or staged[0][:2] != (1, current) or not isinstance(staged[0][2], str):
        raise StepError("Missing or stale document upgrade evidence")
    try:
        payload = json.loads(staged[0][2], object_pairs_hook=_unique)
    except ValueError as error:
        raise StepError("Malformed document upgrade evidence") from error
    if payload != {"marker": marker, "fileOpenScripts": MISSING}:
        raise StepError("Unexpected legacy evidence or additional fields")


def _legacy(db, partitioned: bool, *, verify_choice: bool):
    expected = LEGACY if partitioned else LEGACY[:2]
    if names(db).intersection(LEGACY) != set(expected):
        raise StepError("Retired tables appeared or disappeared")
    if verify_choice:
        # The old application saves scripts off in both cases. Only the
        # partitioned application's default ordinary identity selects System.
        rows = db.execute(
            "SELECT id,schema_version,revision,link_target,json_type(local_html,'$.scripts') "
            "FROM main.browser_preferences LIMIT 2"
        ).fetchall()
        if (len(rows) != 1 or rows[0][:2] != (1, 1) or rows[0][2] < 1
                or rows[0][3:] != ("system" if partitioned else "internal", "false")):
            raise StepError("The verified old build did not save the expected choices")
    result = {}
    for table in expected:
        definition = db.execute("SELECT sql FROM main.sqlite_schema WHERE type='table' AND name=?",
                                (table,)).fetchone()
        rows = db.execute(f"SELECT * FROM main.{table} ORDER BY id LIMIT 3").fetchall()
        if len(rows) != (0 if table == "browser_bookmarks" else 1):
            raise StepError("Unexpected historical settings or bookmark count")
        result[table] = hashlib.sha256(json.dumps([definition, rows]).encode()).hexdigest()
    return result


def _identity(data: Path, partitioned: bool):
    catalog = data / "browser/identities/directory.json"
    if not partitioned:
        if os.path.lexists(catalog):
            raise StepError("An ordinary identity was created for the unpartitioned profile")
        return None
    checked_file(catalog, 256 * 1024)
    key = json.loads(catalog.read_bytes()).get("defaultId")
    if not isinstance(key, str) or not re.fullmatch("idn-[0-9a-f]{32}", key):
        raise StepError("Unexpected historical settings owner")
    path = catalog.parent / key / "settings.sqlite"
    with database(path, historical=True) as db:
        choices = _legacy(db, True, verify_choice=True)
        meta = path.stat()
        return {"settingsSha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                "fileId": meta.st_ino, "modifiedNs": meta.st_mtime_ns, "tables": choices}


def historical_profile(data: Path, *, partitioned: bool):
    current = profile_generation(data)
    with database(data / "taomni.db") as db:
        if names(db).intersection(CORE):
            raise StepError("Historical writer unexpectedly included Core policy rows")
        tables = _legacy(db, partitioned, verify_choice=not partitioned)
    return {"generation": current, "tables": tables, "identity": _identity(data, partitioned)}


def candidate_policy(data: Path, before: dict, *, partitioned: bool, starts: int):
    current = profile_generation(data)
    if current != before.get("generation"):
        raise StepError("A normal upgrade changed the original profile generation")
    target = "system" if partitioned else "ask"
    if starts == 2:
        target = "ask" if partitioned else "system"
    with database(data / "taomni.db") as db:
        tables = _legacy(db, partitioned, verify_choice=not partitioned)
        if tables != before.get("tables"):
            raise StepError("Candidate modified retired Browser rows or schema")
        if starts == 0:
            check_policy(db, current, marker=NONE)
        elif starts in (1, 2):
            check_policy(db, current, committed=(1, 1, starts, 0, target, "migrated", 0))
        else:
            raise StepError("Unexpected document policy restart")
    if _identity(data, partitioned) != before.get("identity"):
        raise StepError("Candidate changed historical identity settings")
    return {"generation": current, "legacyUnchanged": True, "staged": starts == 0,
            "revision": starts or None, "link": target if starts else None,
            "scripts": False if starts else None}
