"""Portable Browser archive controls for the isolated QA backup history."""
from __future__ import annotations
import hashlib
import json
import sqlite3
import zipfile
from contextlib import closing
from pathlib import Path


MEMBER = "browser/portable-v1.json"
OTHER = "configs/tunnels.json"
SESSION = "databases/taomni.db"


def _profile() -> dict:
    identity = {"id": "archived-fixture-id", "name": "QA Restored Identity",
                "enabled": True, "bookmarks": [{"title": "Portable bookmark", "url": "https://book.example/"}],
                "preferences": {"link": "internal", "search": "https://search.example/?q={query}",
                                "network": {"mode": "direct"}, "htmlScripts": False, "htmlNetwork": "block",
                                "htmlRoute": {"mode": "application"}, "showCompleted": True}}
    return {"version": 1, "defaultId": identity["id"], "lastId": identity["id"],
            "identities": [identity], "rules": [], "unavailableTargets": [],
            "startup": "newTab", "historyIncluded": False}


def _manifest(entries: dict[str, bytes]) -> dict:
    manifest = {"formatVersion": 1, "appName": "Taomni", "appVersion": "1", "createdAt": 1,
                "backupScope": "custom", "encrypted": False,
                "files": [{"path": member, "sizeBytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}
                          for member, payload in entries.items()]}
    return manifest


def _write(root: Path, name: str, entries: dict[str, bytes], *, bad_digest=False) -> Path:
    directory = root / "backups"
    directory.mkdir(exist_ok=True)
    path = directory / name
    manifest = _manifest(entries)
    if bad_digest:
        browser = next(row for row in manifest["files"] if row["path"] == MEMBER)
        browser["sha256"] = "0" * 64
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as output:
        output.writestr("manifest.json", json.dumps(manifest))
        for member, payload in entries.items():
            output.writestr(member, payload)
    return path


def seed(root: Path) -> Path:
    return _write(root, "portable-browser.taobak", {MEMBER: json.dumps(_profile()).encode()})


def _session_bytes() -> bytes:
    with closing(sqlite3.connect(":memory:")) as db:
        db.executescript("""
            CREATE TABLE core_document_preferences(
                id INTEGER PRIMARY KEY CHECK(id=1), schema_version INTEGER NOT NULL CHECK(schema_version=1),
                revision INTEGER NOT NULL CHECK(revision>=1), scripts INTEGER NOT NULL CHECK(scripts IN (0,1)),
                link_target TEXT NOT NULL CHECK(link_target IN ('ask','system','plugin')),
                migration TEXT NOT NULL CHECK(migration IN ('migrated','no-source','conflict','invalid','unreadable')),
                link_warning INTEGER NOT NULL CHECK(link_warning IN (0,1)));
            INSERT INTO core_document_preferences VALUES(1,1,19,1,'plugin','migrated',0);
            CREATE TABLE browser_bookmarks(
                id TEXT PRIMARY KEY, title TEXT NOT NULL, url TEXT NOT NULL, created_at INTEGER NOT NULL);
            INSERT INTO browser_bookmarks VALUES('archive-only','Historical profile bookmark','https://old.example/',1);
            CREATE TABLE browser_preferences(
                id INTEGER PRIMARY KEY, schema_version INTEGER NOT NULL, revision INTEGER NOT NULL,
                link_target TEXT NOT NULL, search_template TEXT NOT NULL,
                network TEXT NOT NULL, local_html TEXT NOT NULL);
            INSERT INTO browser_preferences VALUES(
                1,1,9,'system','https://old.example/?q={query}','{"mode":"direct"}',
                '{"scripts":false,"networkPolicy":"ask"}');
            CREATE TABLE browser_download_display(
                id INTEGER PRIMARY KEY CHECK(id=1),show_completed INTEGER NOT NULL CHECK(show_completed IN(0,1)));
            INSERT INTO browser_download_display VALUES(1,0);
            CREATE TABLE core_document_upgrade_input(
                id INTEGER PRIMARY KEY CHECK(id=1), generation TEXT NOT NULL, payload TEXT NOT NULL);
            INSERT INTO core_document_upgrade_input VALUES(
                1,'33333333-3333-4333-8333-333333333333',
                '{"marker":{"kind":"missing"},"fileOpenScripts":{"kind":"value","value":false}}');
            CREATE TABLE qa_restore_marker(value TEXT NOT NULL);
            INSERT INTO qa_restore_marker VALUES('mixed-restore-data');
        """)
        return db.serialize()


def mixed_preview() -> dict:
    return _manifest({MEMBER: json.dumps(_profile()).encode(), OTHER: b"[\n]\n", SESSION: _session_bytes()})


def seed_mixed(root: Path) -> dict:
    # Both byte sequences encode the same safe empty tunnel list. Their
    # digests distinguish an actual restore from a skipped or no-op write.
    before, restored = b"[ ]\r\n", b"[\n]\n"
    tunnel = root / "tunnels.json"
    with tunnel.open("xb") as output:
        output.write(before)
    values = {
        "restore_intent_path": str(root / "restore_intent.json"),
        "pending_restore_path": str(root / ".pending_restore"),
        "restore_journal_path": str(root / "restore_journal.json"),
        "browser_inbox": str(root / ".browser-restore-v1.json"),
        "browser_plan": str(root / ".browser-restore-plan-v1.json"),
        "restored_config": str(tunnel),
        "safety_config": str(root / "backups" / "pre_restore_safety_copy" / tunnel.name),
        "earlier_sha": hashlib.sha256(before).hexdigest(),
        "restored_sha": hashlib.sha256(restored).hexdigest(),
    }
    for kind in ("mixed", "history", "damaged"):
        data = _profile()
        if kind == "history":
            data["historyIncluded"] = True
            data["identities"][0]["history"] = []
        archive = _write(root, f"browser-{kind}.taobak",
                         {MEMBER: json.dumps(data).encode(), OTHER: restored, SESSION: _session_bytes()},
                         bad_digest=kind == "damaged")
        values[kind + "_path"] = str(archive)
        values[kind + "_sha"] = hashlib.sha256(archive.read_bytes()).hexdigest()
    # Keep all three source archives immutable. Only this separate review
    # copy can be replaced during the confirmation race.
    review = root / "backups" / "browser-review.taobak"
    with review.open("xb") as output:
        output.write(Path(values["mixed_path"]).read_bytes())
    replacement = _write(root, ".review-replacement.zip", {MEMBER: json.dumps(_profile()).encode()})
    values.update(review_path=str(review), review_replacement_sha=hashlib.sha256(replacement.read_bytes()).hexdigest())
    return values
