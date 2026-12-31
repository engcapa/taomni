"""Independent archive checks for a local UI backup of a real pre-V2 QA profile."""
from __future__ import annotations

from contextlib import closing
import hashlib
import json
from pathlib import Path, PurePosixPath
import sqlite3
import tempfile
import zipfile

from .document_policy_evidence import LEGACY, check_policy, checked_file, names
from .module_backup_observation import wait_manual_job
from .module_retained_observation import ordinary
from .steps import StepError

SESSION = "databases/taomni.db"
LIMIT = 128 * 1024 * 1024


def _entry(name):
    if not isinstance(name, str) or not name or "\\" in name or ":" in name:
        raise StepError("Invalid archive entry")
    path = PurePosixPath(name)
    if path.is_absolute() or str(path) != name or ".." in path.parts:
        raise StepError("Noncanonical archive entry")
    folded = name.casefold()
    if (folded.startswith(("browser/", "plugins/tao-browser/", ".browser-restore-"))
            or any(part in {"browsing.sqlite", "settings.sqlite", "portable-v1.json"}
                   for part in folded.split("/"))):
        raise StepError("Core backup included a legacy Browser file")
    return name


def _check_snapshot(raw, work: Path, before: dict):
    """Read only a private copy of the one reviewed database, never extracted paths."""
    ordinary(work, directory=True)
    with tempfile.TemporaryDirectory(dir=work, prefix="core-snapshot-") as scratch:
        path = Path(scratch) / "session.sqlite"
        with path.open("xb") as stream:
            stream.write(raw)
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
            db.executescript("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN;")
            if db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
                raise StepError("Archived Core database failed integrity checks")
            tables = names(db)
            if "sessions" not in tables or tables.intersection(LEGACY) != set(before["tables"]):
                raise StepError("The archived session database has the wrong table inventory")
            for table in LEGACY:
                if table in tables and db.execute(f"SELECT 1 FROM main.{table} LIMIT 1").fetchone():
                    raise StepError("Retired Browser data survived the hot backup")
            # The live database has one active pending observation. The backup
            # must retain its empty policy schema without that transient input.
            check_policy(db, before["generation"])


def _validate_zip(path: Path, work: Path, before: dict):
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        if (not entries or len(entries) > 4096 or sum(e.file_size for e in entries) > LIMIT
                or any(e.flag_bits & 1 or e.is_dir() for e in entries)):
            raise StepError("Unexpected archive size, directory or encryption")
        members = {_entry(e.filename).casefold() for e in entries}
        if (len(entries) != len(members) or "manifest.json" not in archive.namelist()
                or SESSION not in archive.namelist()
                or archive.getinfo("manifest.json").file_size > 2 * 1024 * 1024):
            raise StepError("Missing or duplicate backup members")
        manifest = json.loads(archive.read("manifest.json"))
        files = manifest.get("files")
        datasets = manifest.get("pluginDatasets", [])
        if (manifest.get("formatVersion") not in (1, 2) or manifest.get("encrypted") is not False
                or not isinstance(files, list) or any(not isinstance(row, dict) for row in files)
                or not isinstance(datasets, list)
                or any(not isinstance(row, dict) or row.get("slug") == "tao-browser" for row in datasets)):
            raise StepError("Unexpected Core manifest or legacy module dataset")
        inventory = {_entry(row.get("path")): row for row in files}
        if (len(inventory) != len(files) or "manifest.json" in inventory
                or set(inventory) | {"manifest.json"} != set(archive.namelist())):
            raise StepError("Backup manifest does not describe the complete archive")
        for name, row in inventory.items():
            raw = archive.read(name)
            if len(raw) != row.get("sizeBytes") or hashlib.sha256(raw).hexdigest() != row.get("sha256"):
                raise StepError("Backup member size or digest mismatch")
            if name == SESSION:
                _check_snapshot(raw, work, before)
        return {"memberCount": len(files), "sessionSha256": inventory[SESSION]["sha256"],
                "legacyRows": 0, "pendingRows": 0, "portableMember": False}


def read_archive(profile: Path, work: Path, job_id: str, job: dict, before: dict):
    if (job.get("id") != job_id or job.get("operation") != "local"
            or job.get("targetId") != "local" or job.get("phase") != "completed"
            or job.get("error") or job.get("cancelRequested") or job.get("remote")):
        raise StepError("Expected a completed local-only backup")
    path = Path(job.get("localPath") or "")
    if path.parent != profile / "backups" or path.suffix != ".taobak":
        raise StepError("Manual backup did not use the isolated backup directory")
    meta = checked_file(path, LIMIT)
    if meta.st_size != job.get("bytes") or meta.st_size != job.get("total"):
        raise StepError("Backup byte counters disagree with the actual archive")
    try:
        with path.open("rb") as stream:
            initial = hashlib.file_digest(stream, "sha256").hexdigest()
        receipt = _validate_zip(path, work, before)
        with path.open("rb") as stream:
            final = hashlib.file_digest(stream, "sha256").hexdigest()
    except (sqlite3.DatabaseError, zipfile.BadZipFile, ValueError, RuntimeError) as error:
        if isinstance(error, StepError):
            raise
        raise StepError("Invalid Core backup archive") from error
    current = checked_file(path, LIMIT)
    if (initial != final or meta.st_ino != current.st_ino or meta.st_dev != current.st_dev
            or meta.st_mtime_ns != current.st_mtime_ns):
        raise StepError("Backup changed during observation")
    return {**receipt, "jobId": job_id, "archiveSha256": final, "bytes": current.st_size}


def startup_backup(ctx, profile: Path, before: dict):
    previous = ctx.fixture_context.browser_upgrade_prior_jobs
    job_id, job = wait_manual_job(ctx, profile, previous)
    return read_archive(profile, Path(ctx.case_dir).absolute(), job_id, job, before)
