"""The OS handoff gate must not silently pass missing, simulated, stale, or duplicate evidence."""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import time
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch
import yaml
from qa_ui_auto.fixtures import html_system_handoff as fixture
from qa_ui_auto import html_system_observation as obs, html_handoff_receiver as receiver
from qa_ui_auto.steps import StepError
from tauri_webdriver import native_isolation_env

def make(root):
    case = root / receiver.CASE
    case.mkdir()
    return NS(case_id=receiver.CASE, cfg={"app":{"mode":"native"}}, case_dir=case, report_root=root,
              fixtures=("reset_db", "file_open_files", "html_system_handoff"), values={})

def log_phase(value):
    return f"[2026-12-23][10:00:00][taomni::qa::external_handoff][INFO] qa-html-system-handoff {value}\n"

class HandoffTests(unittest.TestCase):
    def test_browser_projection_cannot_be_absent_on_cancel_or_confirmation(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(obs.time, "monotonic", side_effect=range(0,400,6)):
            ctx=make(Path(folder)); ctx.page=NS(evaluate=lambda _:None)
            for name in ("cancelled","confirmed"):
                with self.assertRaises(StepError):obs.assert_handoff(ctx,name,mode="browser")
            for actual,expected in [([], "cancelled"),([receiver.ORIGINAL],"confirmed")]:
                ctx.page=NS(evaluate=lambda _:actual)
                obs.assert_handoff(ctx,expected,mode="browser")
            for wrong in [[receiver.ORIGINAL]*2, ["https://example.invalid/other"]]:
                ctx.page=NS(evaluate=lambda _:wrong)
                with self.assertRaises(StepError):obs.assert_handoff(ctx,"confirmed",mode="browser")

    def test_platform_trace_requires_live_root_and_real_ordered_acceptance(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(obs.platform,"system",return_value="Darwin"), patch.object(obs.time,"monotonic",side_effect=range(0,1000,6)):
            root=Path(folder); fc=make(root); data=root/"native-appdata"; fc.values["_html_system_profile"]=str(data)
            c=NS(fixture_context=fc, case_dir=fc.case_dir); logs=data/"com.taomni.app.qa"/"logs";logs.mkdir(parents=True)
            out=logs/"qa.log"; genuine=["ready","requested-original","platform-accepted"]
            for bad in [[],["ready"],genuine[1:],["ready","requested-original","intercepted"],["ready","requested-original","refused"],["ready","requested-other","platform-accepted"],genuine+genuine[1:]]:
                out.write_text("".join(map(log_phase,bad)),encoding="ascii")
                with self.assertRaises(StepError):obs.assert_handoff(c,"confirmed",mode="native")
            out.write_text("noise [taomni::qa::external_handoff][INFO] qa-html-system-handoff ready\n")
            with self.assertRaises(StepError):obs.assert_handoff(c,"cancelled",mode="native")
            out.write_text(log_phase("ready"));obs.assert_handoff(c,"cancelled",mode="native")
            out.write_text("".join(map(log_phase,genuine)));obs.assert_handoff(c,"confirmed",mode="native")
            with self.assertRaises(StepError):obs.assert_handoff(c,"cancelled",mode="native")

    @unittest.skipUnless(platform.system()=="Linux" and shutil.which("gio"),"requires Linux GIO")
    def test_real_gio_registered_child_receives_only_exact_original(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder).resolve(); fc=make(root); env=native_isolation_env(root); c=NS(fixture_context=fc,case_dir=fc.case_dir)
            with patch.dict(os.environ, {**env, "TAOMNI_QA_SYSTEM_URL_LOG":""}):
                try:
                    fixture.setup(fc);data=Path(env["NEWMOB_DATA_DIR"]); logs=data/"com.taomni.app.qa"/"logs"; logs.mkdir(parents=True)
                    log=logs/"qa.log";log.write_text(log_phase("ready"));obs.assert_handoff(c,"cancelled",mode="native")
                    # A genuine GIO invocation after verifying the disposable association. The receiver never opens the network.
                    subprocess.run(["gio","open",receiver.ORIGINAL],check=True,timeout=5,capture_output=True)
                    record=fc.case_dir/receiver.NAME
                    until=time.monotonic()+4
                    while record.read_bytes()==b"ready\n" and time.monotonic()<until:time.sleep(.01)
                    self.assertEqual(record.read_bytes(),b"ready\nreceived-original\n")
                    with patch.object(obs.time,"monotonic",side_effect=[0,6]),self.assertRaises(StepError):
                        obs.assert_handoff(c,"confirmed",mode="native")  # handler alone is not app dispatch
                    log.write_text("".join(map(log_phase,["ready","requested-original","platform-accepted"])))
                    obs.assert_handoff(c,"confirmed",mode="native")
                    receiver.receive(record,receiver.ORIGINAL)
                    with patch.object(obs.time,"monotonic",side_effect=[0,6]),self.assertRaises(StepError):
                        obs.assert_handoff(c,"confirmed",mode="native")
                finally:fixture.teardown(fc)
                self.assertFalse((Path(env["XDG_CONFIG_HOME"])/"mimeapps.list").exists())
                self.assertFalse((data/"applications"/fixture.DESKTOP).exists())

    @unittest.skipUnless(platform.system()=="Linux","requires Linux isolated paths")
    def test_does_not_touch_existing_configuration_and_refuses_intercepts(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder).resolve();fc=make(root);env=native_isolation_env(root)
            config=Path(env["XDG_CONFIG_HOME"])/"mimeapps.list";config.parent.mkdir();config.write_bytes(b"preserve")
            with patch.dict(os.environ,{**env,"TAOMNI_QA_SYSTEM_URL_LOG":"disallowed"}),self.assertRaisesRegex(RuntimeError,"simulated"):
                fixture.setup(fc)
            with patch.dict(os.environ,{**env,"TAOMNI_QA_SYSTEM_URL_LOG":""}),self.assertRaises(FileExistsError):
                fixture.setup(fc)
            self.assertEqual(config.read_bytes(),b"preserve")
            self.assertFalse((Path(env["XDG_DATA_HOME"])/"applications"/fixture.DESKTOP).exists())

    def test_unregistered_path_or_target_yields_no_forged_original_receipt(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder).resolve();fc=make(root); receipt=fc.case_dir/receiver.NAME;receipt.write_bytes(b"ready\n")
            self.assertEqual(receiver.receive(root/receiver.NAME,receiver.ORIGINAL),2)
            self.assertEqual(receiver.receive(receipt,"https://different.invalid/sensitive"),0)
            self.assertEqual(receipt.read_bytes(),b"ready\nreceived-other\n")

    def test_registered_case_joins_existing_gestures_and_delayed_duplicate_check(self):
        p=next((Path(__file__).resolve().parents[4]/"qa-ui-auto-tests/cases").glob("TC-BROWSER-008*"))
        case=yaml.safe_load(p.read_text()); steps=case["steps"]; r4=next(r for r in case["verification"]["requirements"] if r["id"]=="R4")
        self.assertIn("html_system_handoff",case["fixtures"])
        self.assertEqual([i for i,s in enumerate(steps,1) if "assert_html_system_handoff" in s],[66,74,len(steps)])
        self.assertTrue({66,74,len(steps)}<=set(r4["results"]))
        self.assertIn("html-external-cancel",steps[63]["click"]);self.assertIn("html-external-open",steps[71]["click"])
        self.assertEqual(steps[74]["assert_count"]["equal"],1)
