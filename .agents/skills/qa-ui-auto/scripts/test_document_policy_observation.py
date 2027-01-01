"""Unit contracts for the isolated mixed restore observer. No app is started."""
from contextlib import closing
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace
import sqlite3
import tempfile
from unittest import TestCase
from unittest.mock import Mock, patch
import uuid
import zipfile

from qa_ui_auto import document_policy_observation as observation
from qa_ui_auto.fixtures.browser_portable import seed_mixed, _session_bytes
from qa_ui_auto.steps import StepError


class MixedRestoreEvidenceTest(TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.profile = Path(directory.name).resolve()
        case = self.profile / "case"
        case.mkdir()
        owner = SimpleNamespace(case_id="TC-BV2-006", values=seed_mixed(self.profile), case_dir=case)
        self.ctx = SimpleNamespace(fixture_context=owner, case_dir=case, session=Mock(session_id="original"))
        roots = patch.object(observation, "isolated_data_root", return_value=self.profile)
        self.roots = roots.start()
        self.addCleanup(roots.stop)
        self.database = self.profile / "taomni.db"
        self.log = case / "core-document-restore.jsonl"
        self.advance()

    def advance(self):
        (self.profile / ".profile-state.json").write_text(
            json.dumps({"formatVersion": 1, "generation": str(uuid.uuid4())}), encoding="utf-8")

    def session(self, *, restored=False, raw=False):
        self.database.write_bytes(_session_bytes())
        with closing(sqlite3.connect(self.database)) as db, db:
            db.executescript("""
                CREATE TABLE core_document_link_choice(id INTEGER PRIMARY KEY, revision INTEGER,target TEXT);
                CREATE TABLE core_document_script_choice(id INTEGER PRIMARY KEY, revision INTEGER,scripts INTEGER);
            """)
            if not restored:
                db.execute("DELETE FROM core_document_preferences")
                db.execute("DROP TABLE qa_restore_marker")
                for table in ("browser_preferences", "browser_download_display", "browser_bookmarks"):
                    db.execute(f"DROP TABLE {table}")
                key = json.loads((self.profile / ".profile-state.json").read_text("utf8"))["generation"]
                payload = {"marker": {"kind": "missing"}, "fileOpenScripts": {"kind": "missing"}}
                db.execute("UPDATE core_document_upgrade_input SET generation=?,payload=?",
                           (key, json.dumps(payload)))
            else:
                db.execute("DELETE FROM browser_preferences")
                db.execute("DELETE FROM browser_download_display")
                db.execute("DELETE FROM core_document_upgrade_input")
                if not raw:
                    db.execute("DELETE FROM browser_bookmarks")

    def accept_review(self):
        self.ctx.session.execute.return_value = True
        observation.replace_review_copy(self.ctx, None)

    def test_requires_same_profile_and_original_archives_across_five_observations(self):
        self.session()
        original = self.database.read_bytes()
        observation.run(self.ctx, "before")
        self.accept_review()
        observation.run(self.ctx, "cancelled")
        self.assertEqual(self.database.read_bytes(), original)
        self.session(restored=True)
        safety = Path(self.ctx.fixture_context.values["safety_config"])
        safety.parent.mkdir()
        current = self.profile / "tunnels.json"
        safety.write_bytes(current.read_bytes())
        current.write_bytes(b"[\n]\n")
        self.ctx.session.session_id = "after-restore"
        with self.assertRaisesRegex(StepError, "generation"):
            observation.run(self.ctx, "restored")
        self.advance()
        observation.run(self.ctx, "restored")
        observation.run(self.ctx, "previewed")
        rows = [json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines()]
        self.assertEqual([row["revision"] for row in rows], [None, None, None, 19, 19])
        self.assertEqual([row["stagedEvidence"] for row in rows], [True, True, True, False, False])
        self.assertEqual([row["legacyTables"] for row in rows], [0, 0, 0, 3, 3])
        self.assertEqual([row["standaloneReview"] for row in rows], [False, False, True, False, False])
        self.assertEqual(rows[0]["generation"], rows[1]["generation"])
        self.assertEqual(rows[1]["generation"], rows[2]["generation"])
        self.assertNotEqual(rows[2]["generation"], rows[3]["generation"])
        self.assertEqual(rows[3]["generation"], rows[4]["generation"])
        with self.assertRaisesRegex(StepError, "sequence"):
            observation.run(self.ctx, "previewed")

    def test_cancelled_review_cannot_hide_a_restart_new_generation_or_changed_input(self):
        self.session()
        observation.run(self.ctx, "before")
        self.accept_review()
        self.ctx.session.session_id = "unexpected replacement"
        with self.assertRaisesRegex(StepError, "application session"):
            observation.run(self.ctx, "cancelled")
        self.ctx.session.session_id = "original"
        self.advance()
        self.session()
        with self.assertRaisesRegex(StepError, "generation"):
            observation.run(self.ctx, "cancelled")
        Path(self.ctx.fixture_context.values["review_path"]).write_bytes(b"changed again")
        with self.assertRaisesRegex(StepError, "review archive changed"):
            observation.run(self.ctx, "cancelled")
        self.assertEqual(len(self.log.read_text(encoding="utf8").splitlines()), 2)

    def test_daemon_cannot_create_retired_state_or_drop_staged_input_before_restore(self):
        self.session()
        with closing(sqlite3.connect(self.database)) as db, db:
            db.execute("CREATE TABLE browser_preferences(id INTEGER)")
        with self.assertRaisesRegex(StepError, "retired tables"):
            observation.run(self.ctx, "before")
        self.session()
        with closing(sqlite3.connect(self.database)) as db, db:
            db.execute("DELETE FROM core_document_upgrade_input")
        with self.assertRaisesRegex(StepError, "Missing or stale"):
            observation.run(self.ctx, "before")
        self.assertFalse(self.log.exists())

    def test_every_unrelated_change_must_be_detected_before_writing_the_race_copy(self):
        self.session()
        observation.run(self.ctx, "before")
        owner = self.ctx.fixture_context
        review = Path(owner.values["review_path"])
        old = review.read_bytes()
        for name in ("history", "damaged"):
            archive = Path(owner.values[f"{name}_path"])
            source = archive.read_bytes()
            archive.write_bytes(b"modified")
            with self.assertRaisesRegex(StepError, "archive changed"):
                self.accept_review()
            archive.write_bytes(source)
        self.log.write_text("{}", encoding="utf8")
        with self.assertRaisesRegex(StepError, "evidence changed"):
            self.accept_review()
        self.assertEqual(review.read_bytes(), old)

    def test_archive_specific_markers_must_be_empty_without_creating_an_online_directory(self):
        self.session(restored=True)
        for directory in ("browser/private", "browser/private-sessions", "browser/identities", "plugins/tao-browser"):
            path = self.profile / directory
            path.mkdir(parents=True)
            with self.assertRaisesRegex(StepError, "provisioned"):
                observation.observe(self.profile, True)
            path.rmdir()
        for query, expected in [
            ("INSERT INTO browser_download_display VALUES(1,1)", "download choice"),
            ("INSERT INTO browser_preferences VALUES(1,1,0,'internal','','','')", "preference"),
            ("INSERT INTO core_document_upgrade_input VALUES(1,'old','{}')", "pending evidence"),
            ("INSERT INTO browser_bookmarks VALUES('new','other','different',1)", "bookmark"),
            ("DROP TABLE browser_bookmarks", "lost"),
        ]:
            self.session(restored=True)
            with closing(sqlite3.connect(self.database)) as db, db:
                db.execute(query)
            with self.assertRaisesRegex(StepError, expected):
                observation.observe(self.profile, True)

    def test_wrong_case_unknown_phase_and_altered_archive_never_read_the_profile(self):
        self.ctx.fixture_context.case_id = "TC-BROWSER-049"
        with self.assertRaises(StepError):
            observation.run(self.ctx, "before")
        self.ctx.fixture_context.case_id = "TC-BV2-006"
        with self.assertRaises(StepError):
            observation.run(self.ctx, {"path": "outside.sqlite"})
        self.roots.assert_not_called()
        Path(self.ctx.fixture_context.values["mixed_path"]).write_bytes(b"changed")
        with self.assertRaisesRegex(StepError, "archive changed"):
            observation.run(self.ctx, "before")
        self.assertFalse(self.log.exists())

    def test_replacement_requires_a_visible_review_and_preserves_all_source_archives(self):
        owner = self.ctx.fixture_context
        self.session()
        observation.run(self.ctx, "before")
        review = Path(owner.values["review_path"])
        digest = lambda path: hashlib.sha256(path.read_bytes()).hexdigest()
        self.ctx.session.execute.return_value = False
        with self.assertRaisesRegex(StepError, "visible"):
            observation.replace_review_copy(self.ctx, None)
        self.assertEqual(digest(review), owner.values["mixed_sha"])
        self.ctx.session.execute.return_value = True
        with self.assertRaises(StepError):
            observation.replace_review_copy(self.ctx, {"path": str(review)})
        observation.replace_review_copy(self.ctx, None)
        self.assertEqual(digest(review), owner.values["review_replacement_sha"])
        with zipfile.ZipFile(review) as archive:
            self.assertCountEqual(archive.namelist(), ["manifest.json", "browser/portable-v1.json"])
        for name in ("mixed", "history", "damaged"):
            self.assertEqual(digest(Path(owner.values[f"{name}_path"])), owner.values[f"{name}_sha"])
        with self.assertRaises(StepError):
            observation.replace_review_copy(self.ctx, None)

    def test_replacement_never_overwrites_an_unrecognized_copy(self):
        review = Path(self.ctx.fixture_context.values["review_path"])
        review.write_bytes(b"unrecognized")
        with self.assertRaisesRegex(StepError, "input changed"):
            observation.replace_review_copy(self.ctx, None)
        self.assertEqual(review.read_bytes(), b"unrecognized")

    def test_stale_import_intent_raw_bookmark_and_unexpected_policy_fail_verification(self):
        self.session(restored=True, raw=True)
        with self.assertRaisesRegex(StepError, "raw Browser bookmark"):
            observation.observe(self.profile, True)
        self.session(restored=True)
        for marker in ("restore_intent.json", ".pending_restore", "restore_journal.json",
                       ".browser-restore-v1.json", ".browser-restore-plan-v1.json"):
            path = self.profile / marker
            path.write_bytes(b"pending")
            with self.assertRaises(StepError):
                observation.observe(self.profile, True)
            path.unlink()
        for change in ("UPDATE core_document_preferences SET scripts=0",
                       "UPDATE core_document_preferences SET revision=20",
                       "UPDATE core_document_preferences SET link_target='system'",
                       "DELETE FROM qa_restore_marker"):
            self.session(restored=True)
            with closing(sqlite3.connect(self.database)) as db, db:
                db.execute(change)
            with self.assertRaises(StepError):
                observation.observe(self.profile, True)
