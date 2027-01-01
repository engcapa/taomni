"""Continuity is a read-only identity observation, not a cookie or rendering result."""
import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch
import yaml
from qa_ui_auto import regular_store_observation as probe
from qa_ui_auto.steps import StepError
from tauri_webdriver import native_isolation_env

class RegularStore(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory(); self.addCleanup(tmp.cleanup);self.root=Path(tmp.name).resolve()
        self.env=native_isolation_env(self.root); p=patch.dict(os.environ,self.env);p.start();self.addCleanup(p.stop)
        self.case=self.root/probe.CASE;self.case.mkdir()
        self.fc=NS(report_root=self.root,case_id=probe.CASE,case_dir=self.case,cfg={"app":{"mode":"native"}},
                   fixtures=("reset_db",),values={})
        self.c=NS(fixture_context=self.fc,case_dir=self.case)
        self.identities=Path(self.env["NEWMOB_DATA_DIR"])/"com.taomni.app.qa"/"browser"/"identities"
        self.owner=self.identities/"ordinary-test";self.site=self.owner/"sites"/"1000000000000001"/"data"
        self.site.mkdir(parents=True)
        self.catalog=self.identities/"directory.json"
        self.catalog.write_text(json.dumps({"defaultId":"ordinary-test","identities":[{"id":"ordinary-test","state":"active"}]}))
        self.report=self.case/"browser-regular-store-continuity.jsonl"

    def test_same_physical_directories_without_listing_or_opening_the_engine_data(self):
        original=Path.iterdir
        def no_contents(path):
            self.assertNotEqual(path,self.site)
            return original(path)
        with patch.object(Path,"iterdir",no_contents),patch.object(probe.platform,"system",return_value="Linux"):
            probe.observe(self.c,"record");probe.observe(self.c,"compare")
        data=[json.loads(x)for x in self.report.read_text().splitlines()]
        self.assertEqual(data[1]["engineDirectory"],"same");self.assertTrue(data[1]["passed"])
        for private in ["ordinary-test",str(self.root),"1000000000000001"]:
            self.assertNotIn(private,self.report.read_text())

    def test_optional_marker_cannot_change_directory_or_cookie_checks(self):
        from qa_ui_auto import regular_storage_marker_observation as marker
        with patch.object(probe.platform,"system",return_value="Linux"), patch.object(marker,"observe",side_effect=["present","absent"]):
            probe.observe(self.c,"record");probe.observe(self.c,"compare")
        row=json.loads(self.report.read_text().splitlines()[-1])
        self.assertEqual(row["fixtureStorageContinuity"],"not-retained")
        self.assertEqual(row["engineDirectory"],"same")
        self.assertTrue(row["passed"])  # directory only, never a cookie or storage proof

    def test_same_path_with_replaced_physical_directory_fails_and_cannot_rebaseline(self):
        with patch.object(probe.platform,"system",return_value="Linux"):
            probe.observe(self.c,"record")
            self.site.rename(self.site.with_name("retired"));self.site.mkdir()
            with self.assertRaises(StepError):probe.observe(self.c,"compare")
            with self.assertRaises(StepError):probe.observe(self.c,"record")
        failed=json.loads(self.report.read_text().splitlines()[1])
        self.assertEqual((failed["identityDirectory"],failed["engineDirectory"],failed["passed"]),("same","changed",False))

    def test_refuses_unowned_ambiguous_or_linked_tree(self):
        with self.assertRaises(StepError):probe.observe(self.c,"compare")
        other=self.owner/"sites"/"2000000000000002";other.mkdir()
        with self.assertRaises(StepError):probe.snapshot(self.fc,"Windows")
        other.rmdir()
        self.catalog.write_text(json.dumps({"defaultId":"../outside","identities":[{"id":"../outside","state":"active"}]}))
        with self.assertRaises(StepError):probe.snapshot(self.fc,"Windows")

    def test_application_only_on_darwin_is_not_a_wk_store_attestation(self):
        # Supply the actual test host isolation when selecting Darwin's evidence contract.
        with patch.object(probe,"native_isolation_env",return_value=self.env),patch.object(probe.platform,"system",return_value="Darwin"):
            probe.observe(self.c,"record");probe.observe(self.c,"compare")
        fact=json.loads(self.report.read_text().splitlines()[-1])
        self.assertEqual((fact["identityDirectory"],fact["engineDirectory"]),("same","not-addressed"))

    def test_symlinked_data_directory_is_not_compared_or_followed(self):
        self.site.rename(self.site.with_name("retired"))
        try:self.site.symlink_to(self.site.with_name("retired"),target_is_directory=True)
        except OSError:self.skipTest("Host cannot create a disposable directory link")
        with self.assertRaises(StepError):probe.snapshot(self.fc,"Windows")

    def test_exact_case_preserves_server_cookie_pair_and_true_confirmed_restart(self):
        p=next((Path(__file__).resolve().parents[4]/"qa-ui-auto-tests/cases").glob("TC-BROWSER-010*.yaml"))
        c=yaml.safe_load(p.read_text()); s=c["steps"];r=next(x for x in c["verification"]["requirements"]if x["id"]=="R-STORE-CONTINUITY")
        self.assertEqual([i for i,x in enumerate(s,1) if "assert_regular_store_continuity" in x],[91,108])
        self.assertIn("native_restart_app",s[91])
        self.assertTrue({84,91,108,111}<=set(r["results"]))
        before,after=s[83]["assert_site_requests"],s[110]["assert_site_requests"]
        self.assertEqual((before["persist"],before["session"],after["persist"],after["session"],after["cookie_valid"]),(True,True,True,False,True))
