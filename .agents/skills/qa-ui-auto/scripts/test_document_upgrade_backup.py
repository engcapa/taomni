"""Offline ZIP, job ownership and SQLite contracts for the fixed Windows upgrade cases."""
from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import uuid
import zipfile

from qa_ui_auto import document_upgrade_backup as subject
from qa_ui_auto.steps import StepError


def snapshot(partitioned, change=""):
    with closing(sqlite3.connect(":memory:")) as db:
        db.executescript("""
            CREATE TABLE sessions(id TEXT PRIMARY KEY);
            CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY);
            CREATE TABLE browser_bookmarks(id TEXT PRIMARY KEY);
            CREATE TABLE core_document_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
                revision INTEGER,scripts INTEGER,link_target TEXT,migration TEXT,link_warning INTEGER);
            CREATE TABLE core_document_link_choice(id INTEGER PRIMARY KEY, revision INTEGER,target TEXT);
            CREATE TABLE core_document_script_choice(id INTEGER PRIMARY KEY, revision INTEGER,scripts INTEGER);
            CREATE TABLE core_document_upgrade_input(id INTEGER PRIMARY KEY,generation TEXT,payload TEXT);
        """)
        if partitioned:
            db.execute("CREATE TABLE browser_download_display(id INTEGER PRIMARY KEY)")
        if change:
            db.execute(change)
        return db.serialize()


class HotBackupTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.path = self.root / "backups/case.taobak"
        self.path.parent.mkdir()
        self.work = self.root / "evidence"
        self.work.mkdir()
        self.job_id = str(uuid.uuid4())
        self.job = {"id": self.job_id, "targetId": "local", "operation": "local", "phase": "completed",
                    "localPath": str(self.path), "remote": None, "error": None, "cancelRequested": False}
        self.before = {"generation": str(uuid.uuid4()), "tables": {"browser_bookmarks": "", "browser_preferences": ""}}

    def make(self, *, partitioned=False, change="", extra=None, edit=None, unlisted=False):
        files = {subject.SESSION: snapshot(partitioned, change), "configs/theme.json": b"private-config"}
        if extra:
            files[extra] = b"unrelated"
        manifest = {"formatVersion": 1, "encrypted": False, "files": [
            {"path": name, "sizeBytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            for name, data in files.items()
        ]}
        if edit:
            edit(manifest)
        with zipfile.ZipFile(self.path, "w", compression=zipfile.ZIP_DEFLATED) as out:
            out.writestr("manifest.json", json.dumps(manifest))
            for name, data in files.items():
                out.writestr(name, data)
            if unlisted:
                out.writestr("unlisted", "no hash")
        self.job.update(bytes=self.path.stat().st_size, total=self.path.stat().st_size)

    def check(self, **overrides):
        return subject.read_archive(self.root, self.work, self.job_id, {**self.job, **overrides}, self.before)

    def test_current_manual_job_compares_the_real_zip_and_retains_no_paths_or_payloads(self):
        self.make()
        digest = hashlib.sha256(self.path.read_bytes()).hexdigest()
        previous = {str(uuid.uuid4())}
        owner = SimpleNamespace(browser_upgrade_prior_jobs=previous)
        ctx = SimpleNamespace(case_dir=self.work, fixture_context=owner)
        with patch.object(subject, "wait_manual_job", return_value=(self.job_id, self.job)) as wait:
            result = subject.startup_backup(ctx, self.root, self.before)
        wait.assert_called_once_with(ctx, self.root, previous)
        self.assertEqual(result["archiveSha256"], digest)
        self.assertEqual(result["memberCount"], 2)
        self.assertEqual(result["legacyRows"], 0)
        self.assertEqual(result["pendingRows"], 0)
        self.assertFalse(result["portableMember"])
        self.assertEqual(result["jobId"], self.job_id)
        self.assertNotIn("private-config", json.dumps(result))
        self.assertNotIn(str(self.root), json.dumps(result))
        self.assertFalse(list(self.work.iterdir()))
        self.assertEqual(hashlib.sha256(self.path.read_bytes()).hexdigest(), digest)

    def test_both_historical_table_shapes_keep_empty_tables_but_never_seed_rows(self):
        self.before["tables"]["browser_download_display"] = ""
        self.make()
        with self.assertRaisesRegex(StepError, "table inventory"):
            self.check()
        self.make(partitioned=True)
        self.assertEqual(self.check()["pendingRows"], 0)
        for table in self.before["tables"]:
            self.make(partitioned=True, change=f"INSERT INTO {table} VALUES(1)")
            with self.subTest(table=table), self.assertRaisesRegex(StepError, "Retired"):
                self.check()
        self.assertFalse(list(self.work.iterdir()))

    def test_stale_migration_metadata_and_a_synthetic_commit_are_not_backup_inputs(self):
        for query in [
            "INSERT INTO core_document_upgrade_input VALUES(1,'previous','{}')",
            "INSERT INTO core_document_preferences VALUES(1,1,1,0,'ask','migrated',0)",
            "INSERT INTO core_document_link_choice VALUES(1,1,'system')",
            "DROP TABLE sessions",
            "DROP TABLE core_document_script_choice",
        ]:
            self.make(change=query)
            with self.subTest(query=query), self.assertRaises(StepError):
                self.check()

    def test_wrong_job_and_displaced_or_hardlinked_archive_are_rejected_before_reading(self):
        self.make()
        for override in [
            {"id": str(uuid.uuid4())}, {"operation": "upload"}, {"targetId": "provider"},
            {"phase": "queued"}, {"error": "not completed"}, {"cancelRequested": True},
            {"remote": {"other": True}}, {"localPath": str(self.root / "elsewhere.taobak")},
            {"total": None}, {"bytes": self.job["bytes"] - 1},
        ]:
            with self.subTest(overrides=override), self.assertRaises(StepError):
                self.check(**override)
        (self.root / "alias").hardlink_to(self.path)
        with self.assertRaisesRegex(StepError, "linked"):
            self.check()

    def test_hidden_or_unlisted_legacy_members_and_unrelated_bad_digests_fail_independently(self):
        for name in ["browser/portable-v1.json", "Browser/private/key", "plugins/tao-browser/data/index",
                     "configs/settings.sqlite", "other/../payload", "nested\\file"]:
            self.make(extra=name)
            with self.subTest(name=name), self.assertRaises(StepError):
                self.check()
        self.make(unlisted=True)
        with self.assertRaisesRegex(StepError, "complete archive"):
            self.check()
        for mutation in [
            lambda m: m["files"][-1].update(sha256="0" * 64),
            lambda m: m["files"][0].update(sizeBytes=0),
            lambda m: m["files"].append(m["files"][0]),
            lambda m: m.update(pluginDatasets=[{"slug": "tao-browser"}]),
            lambda m: m.update(encrypted=True),
        ]:
            self.make(edit=mutation)
            with self.assertRaises(StepError):
                self.check()
