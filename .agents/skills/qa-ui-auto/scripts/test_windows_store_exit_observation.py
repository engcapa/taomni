"""Exercise the actual read-only observer on physical files in fresh isolation."""
from pathlib import Path
import json
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch
import os

from tauri_webdriver import native_isolation_env
from qa_ui_auto import regular_store_observation as store
from qa_ui_auto import windows_store_exit_observation as event
from qa_ui_auto.steps import StepError

PREFIX = b"[2026-12-23][10:01:02][taomni::qa::browser_store][INFO] "
BIND = PREFIX+b"native site binding: OwnedPersistent\r\n"
NORMAL = PREFIX+b"original regular site release: Normal\r\n"


class WindowsSiteExit(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory();self.addCleanup(tmp.cleanup);self.root=Path(tmp.name).resolve()
        m=patch.object(store.platform,"system",return_value="Windows");m.start();self.addCleanup(m.stop)
        self.env=native_isolation_env(self.root);p=patch.dict(os.environ,self.env);p.start();self.addCleanup(p.stop)
        self.case=self.root/store.CASE;self.case.mkdir()
        self.fc=NS(report_root=self.root,case_id=store.CASE,case_dir=self.case,cfg={"app":{"mode":"native"}},fixtures=("reset_db",),values={})
        self.ctx=NS(fixture_context=self.fc,case_dir=self.case);home=Path(self.env["NEWMOB_DATA_DIR"])/"com.taomni.app.qa"
        ids=home/"browser"/"identities";(ids/"ordinary-test"/"sites"/"1000000000000001"/"data").mkdir(parents=True)
        (ids/"directory.json").write_text(json.dumps({"defaultId":"ordinary-test","identities":[{"id":"ordinary-test","state":"active"}]}))
        self.log=home/"logs"/"Taomni QA.log";self.log.parent.mkdir();self.log.write_bytes(NORMAL+BIND)
        self.report=self.case/"browser-regular-store-continuity.jsonl"

    def append(self, data):
        with self.log.open("ab")as f:f.write(data)

    def test_actual_before_and_after_requires_a_new_normal_release_before_original_regular_rebind(self):
        store.observe(self.ctx,"record");self.append(b"unrelated private line must not be exported\n"+NORMAL+BIND)
        self.assertIn("not website data",store.observe(self.ctx,"compare"))
        rows=[json.loads(x)for x in self.report.read_text().splitlines()]
        self.assertEqual([r["originalSiteRelease"]for r in rows],["armed","normal-before-rebind"]);self.assertTrue(rows[-1]["passed"])
        self.assertNotIn("unrelated",self.report.read_text());self.assertNotIn(str(self.root),self.report.read_text())

    def test_an_old_normal_release_at_the_same_path_is_not_current(self):
        store.observe(self.ctx,"record");self.append(BIND)
        with self.assertRaises(StepError):store.observe(self.ctx,"compare")
        self.assertFalse(json.loads(self.report.read_text().splitlines()[-1])["passed"])

    def test_failure_timeout_spoof_duplicate_and_wrong_order_do_not_qualify(self):
        for rows in [b"",NORMAL,NORMAL+NORMAL+BIND,BIND+NORMAL,NORMAL.replace(b"Normal",b"Failed")+BIND,
                     NORMAL.replace(b"Normal",b"Unconfirmed")+BIND,NORMAL.replace(b"taomni::qa::browser_store",b"guest")+BIND]:
            with self.subTest(rows=rows):
                self.fc.values={};self.log.write_bytes(BIND);store.observe(self.ctx,"record");self.append(rows)
                with self.assertRaises(StepError):store.observe(self.ctx,"compare")

    def test_replaced_physical_log_and_foreign_case_are_rejected(self):
        store.observe(self.ctx,"record");self.log.rename(self.log.with_suffix(".old"));self.log.write_bytes(BIND+NORMAL+BIND)
        with self.assertRaises(StepError):store.observe(self.ctx,"compare")
        self.fc.case_id="TC-BROWSER-001"
        with self.assertRaises(StepError):event.observe(self.fc,"compare",store._stat)
