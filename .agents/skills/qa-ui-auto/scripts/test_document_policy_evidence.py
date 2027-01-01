"""Drive the profile and generation checks against real, disposable SQLite files."""
from contextlib import closing
import json
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
import uuid

from qa_ui_auto import document_policy_evidence as evidence
from qa_ui_auto.browser_upgrade_writer import BASELINE, CASE, save_document_choices
from qa_ui_auto.steps import StepError


def legacy(path, *, partitioned, selected):
    path.parent.mkdir(exist_ok=True, parents=True)
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript("""
            CREATE TABLE browser_bookmarks(id TEXT PRIMARY KEY, title TEXT, url TEXT, created_at INTEGER);
            CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
                revision INTEGER, link_target TEXT, search_template TEXT, network TEXT, local_html TEXT);
        """)
        db.execute("INSERT INTO browser_preferences VALUES(1,1,?,?,?,?,?)",
                   (int(selected), "system" if selected and partitioned else "internal",
                    "private-search", "private-network", json.dumps({"scripts": not selected})))
        if partitioned:
            db.executescript("""
                CREATE TABLE browser_download_display(id INTEGER PRIMARY KEY,show_completed INTEGER);
                INSERT INTO browser_download_display VALUES(1,1);
            """)


def stored_inputs(db, key, *, marker=evidence.NONE):
    db.executescript("""
        CREATE TABLE core_document_upgrade_input(id INTEGER PRIMARY KEY,generation TEXT,payload TEXT);
        CREATE TABLE core_document_link_choice(id INTEGER PRIMARY KEY, revision INTEGER,target TEXT);
        CREATE TABLE core_document_script_choice(id INTEGER PRIMARY KEY, revision INTEGER,scripts INTEGER);
    """)
    db.execute("INSERT INTO core_document_upgrade_input VALUES(1,?,?)",
               (key, json.dumps({"marker": marker, "fileOpenScripts": {"kind": "missing"}})))


class UpgradePolicyTest(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.generation = str(uuid.uuid4())
        self.state = self.root / ".profile-state.json"
        self.state.write_text(json.dumps({"formatVersion": 1, "generation": self.generation}), "utf8")
        self.main = self.root / "taomni.db"

    def start(self, partitioned=False):
        self.partitioned = partitioned
        legacy(self.main, partitioned=partitioned, selected=not partitioned)
        if partitioned:
            key = "idn-" + "e" * 32
            catalog = self.root / "browser/identities/directory.json"
            self.identity = catalog.parent / key / "settings.sqlite"
            legacy(self.identity, partitioned=True, selected=True)
            catalog.write_text(json.dumps({"defaultId": key}), "utf8")
        self.before = evidence.historical_profile(self.root, partitioned=partitioned)
        for content in ["private-network", "private-search", "idn-", str(self.root)]:
            self.assertNotIn(content, json.dumps(self.before))
        with closing(sqlite3.connect(self.main)) as db, db:
            db.execute("""CREATE TABLE core_document_preferences(id INTEGER PRIMARY KEY,
                schema_version INTEGER,revision INTEGER,scripts INTEGER,link_target TEXT,
                migration TEXT,link_warning INTEGER)""")
            stored_inputs(db, self.generation)

    def sql(self, sql, params=(), *, identity=False):
        with closing(sqlite3.connect(self.identity if identity else self.main)) as db, db:
            db.execute(sql, params)

    def check(self, starts):
        return evidence.candidate_policy(self.root, self.before, partitioned=self.partitioned, starts=starts)

    def commit(self, target):
        self.sql("DELETE FROM core_document_upgrade_input")
        self.sql("INSERT INTO core_document_preferences VALUES(1,1,1,0,?,'migrated',0)", (target,))

    def transition(self, partitioned):
        self.start(partitioned)
        original = self.main.read_bytes()
        if partitioned:
            frozen = self.identity.read_bytes()
        self.assertTrue(self.check(0)["staged"])
        self.assertEqual(self.main.read_bytes(), original)
        selected, changed = ("system", "ask") if partitioned else ("ask", "system")
        self.commit(selected)
        self.assertEqual(self.check(1)["link"], selected)
        with self.assertRaisesRegex(StepError, "preference"):
            self.check(2)
        self.sql("UPDATE core_document_preferences SET revision=2,link_target=?", (changed,))
        persisted = self.check(2)
        self.assertEqual(persisted["revision"], 2)
        self.assertEqual(persisted["link"], changed)
        self.assertFalse(persisted["scripts"])
        if partitioned:
            self.assertEqual(self.identity.read_bytes(), frozen)
            self.assertFalse(any(self.identity.parent.glob("settings.sqlite-*")))

    def test_0613_legacy_app_row_stages_then_user_link_wins(self):
        self.transition(False)

    def test_ordinary_identity_wins_over_app_and_evidence_never_writes_its_db(self):
        self.transition(True)

    def test_nondefault_identity_choice_cannot_be_inferred_from_the_stale_application_row(self):
        self.start(True)
        self.commit("ask")
        with self.assertRaisesRegex(StepError, "preference"):
            self.check(1)
        self.sql("UPDATE core_document_preferences SET link_target='system'")
        self.assertEqual(self.check(1)["revision"], 1)
        self.sql("UPDATE browser_preferences SET network='altered'", identity=True)
        with self.assertRaisesRegex(StepError, "identity settings"):
            self.check(1)

    def test_missing_stage_wrong_generation_or_unrequested_data_block_the_receipt(self):
        self.start()
        for payload in [
            "wrong",
            '{"marker":{"kind":"missing"},"fileOpenScripts":{"kind":"missing"}}',
            '{"marker":{"kind":"value","value":{"kind":"none"}},"fileOpenScripts":{"kind":"missing"},"proxy":1}',
            '{"marker":null,"marker":{"kind":"value","value":{"kind":"none"}},"fileOpenScripts":{"kind":"missing"}}',
        ]:
            self.sql("UPDATE core_document_upgrade_input SET payload=?", (payload,))
            with self.assertRaises(StepError):
                self.check(0)
        self.sql("UPDATE core_document_upgrade_input SET generation='another'")
        with self.assertRaisesRegex(StepError, "stale"):
            self.check(0)
        self.sql("DELETE FROM core_document_upgrade_input")
        with self.assertRaisesRegex(StepError, "Missing"):
            self.check(0)

    def test_extension_tables_and_rewritten_business_rows_cannot_silently_pass(self):
        self.start()
        self.sql("CREATE TABLE browser_download_display(id INTEGER PRIMARY KEY)")
        with self.assertRaisesRegex(StepError, "Retired tables"):
            self.check(0)
        self.sql("DROP TABLE browser_download_display")
        self.sql("UPDATE browser_preferences SET network='a different setting'")
        with self.assertRaisesRegex(StepError, "modified retired"):
            self.check(0)

    def test_commit_must_consume_exactly_one_staging_record_and_no_pending_choices(self):
        self.start()
        self.sql("INSERT INTO core_document_preferences VALUES(1,1,1,0,'ask','migrated',0)")
        with self.assertRaisesRegex(StepError, "retained pending evidence"):
            self.check(1)
        self.sql("DELETE FROM core_document_upgrade_input")
        for table in ["core_document_script_choice", "core_document_link_choice"]:
            self.sql(f"INSERT INTO {table} VALUES(1,1,0)")
            with self.assertRaisesRegex(StepError, "pending document choice"):
                self.check(1)
            self.sql(f"DELETE FROM {table}")
        for column, value in [("scripts", 1), ("migration", "no-source"), ("link_warning", 1)]:
            self.sql(f"UPDATE core_document_preferences SET {column}=?", (value,))
            with self.assertRaisesRegex(StepError, "preference"):
                self.check(1)
            self.sql("UPDATE core_document_preferences SET scripts=0,migration='migrated',link_warning=0")
        self.state.write_text(json.dumps({"generation": str(uuid.uuid4())}), "utf8")
        with self.assertRaisesRegex(StepError, "generation"):
            self.check(1)

    def test_history_with_a_sidecar_or_hardlink_is_rejected(self):
        self.start(True)
        companion = self.identity.with_name("settings.sqlite-wal")
        companion.write_bytes(b"pending")
        with self.assertRaisesRegex(StepError, "sidecar"):
            self.check(0)
        companion.unlink()
        companion.hardlink_to(self.identity)
        with self.assertRaisesRegex(StepError, "linked"):
            self.check(0)

    def test_only_the_pinned_historical_ui_can_save_the_selected_link(self):
        for case in (CASE, BASELINE):
            actions = []
            save_document_choices(lambda name, value: actions.append((name, value)), case)
            clicks = [value for name, value in actions if name == "click"]
            self.assertIn('[data-testid="browser-local-html-scripts"]', clicks)
            self.assertEqual('[data-testid="browser-link-default-system"]' in clicks, case == BASELINE)
            self.assertIn('[data-tab-type="settings"] [data-testid="tab-close"]', clicks[-1])
            self.assertFalse(any(name in ("seed_storage", "invoke") for name, _ in actions))
