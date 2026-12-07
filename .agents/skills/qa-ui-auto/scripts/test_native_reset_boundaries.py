"""Reset every run-owned configuration namespace between native cases."""
import os
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import tauri_webdriver as native
from native_build import QA_APP_ID
from qa_ui_auto.fixtures import reset_db


class NativeResetBoundariesTest(unittest.TestCase):
    @unittest.skipUnless(os.name == "nt", "Win32 long-path cleanup regression")
    def test_windows_reset_removes_real_long_mail_cache_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            run = Path(directory) / "run"
            env = native.native_isolation_env(run)
            profile = Path(env["NEWMOB_DATA_DIR"]) / QA_APP_ID
            long_file = profile / "mail-cache" / ("account-" + "a" * 70) / "objects" / "35" / ("b" * 64 + ".eml.gz")
            while len(str(long_file)) < 300:
                long_file = long_file.parent / ("nested-" + "n" * 25) / long_file.name
            extended = Path("\\\\?\\" + str(long_file.absolute()))
            extended.parent.mkdir(parents=True)
            extended.write_bytes(b"isolated QA mail fixture")
            self.assertTrue(extended.is_file())
            unrelated = run / "preserved.txt"
            unrelated.write_text("outside the QA profile", encoding="utf-8")
            with patch.dict(os.environ, env):
                reset_db._reset_native(SimpleNamespace(report_root=run))
            self.assertFalse(extended.exists())
            self.assertFalse(profile.exists())
            self.assertEqual(unrelated.read_text(encoding="utf-8"), "outside the QA profile")

    def test_renderer_reset_removes_workspace_and_ide_state_but_retains_unrelated_keys(self):
        session = Mock()
        session.execute.side_effect = [True, True]
        with patch.object(reset_db, "_native_profile_targets") as boundary:
            reset_db.reset_native_renderer(SimpleNamespace(), session)
        boundary.assert_called_once()
        reset_script = session.execute.call_args_list[0].args[0]
        keys = json.loads(reset_script.split("const keys = ")[1].split(";")[0])
        prefixes = json.loads(reset_script.split("const prefixes = ")[1].split(";")[0])
        previous_case = {
            "taomni.platformWorkspaces.v1": "previous host files and sessions",
            "taomni.workspaceDocuments.recovery.v1": "previous unsaved draft",
            "taomni.mergeToolWindowRail": "false",
            "taomni.sidebarCollapsedByGroup.v1": "previous navigation",
            "taomni.quickConnectVisible": "true",
            "taomni.codeWorkspace.toolWindowStripes.v1": "previous stripe placement",
            "taomni.codeWorkspace.lspJavaSettings.v1": "previous language settings",
            "taomni.recentWorkspaces.v1": "previous project",
            "taomni.newFeature.preference": "previous unknown preference",
            "taomni.qa.resizeTrace.v1": "1",
            "unrelated.website.preference": "preserved",
        }
        retained = {key: value for key, value in previous_case.items()
                    if key not in keys and not any(key.startswith(prefix) for prefix in prefixes)}
        self.assertEqual(retained, {"unrelated.website.preference": "preserved"})
        self.assertIn("window.location.reload()", reset_script)
        self.assertIn("__QA_UI_AUTO_RESET_PENDING__ !== true", session.execute.call_args_list[1].args[0])
        session.install_console_hook.assert_called_once()

    def test_renderer_reset_restores_current_case_jdk_after_removing_previous_jdk(self):
        session = Mock()
        session.execute.side_effect = [True, True]
        with patch.object(reset_db, "_native_profile_targets"):
            reset_db.reset_native_renderer(SimpleNamespace(), session, tooling_java_home="/qa/current-jdk-25")
        script = session.execute.call_args_list[0].args[0]
        jdk = json.loads(script.split("const toolingJavaHome = ")[1].split(";")[0])
        self.assertEqual(jdk, "/qa/current-jdk-25")
        self.assertLess(script.index("localStorage.removeItem(key)"), script.index("localStorage.setItem("))
        self.assertLess(script.index("localStorage.setItem("), script.index("window.location.reload()"))
        self.assertIn("'taomni.codeWorkspace.lspJavaHome.v1', toolingJavaHome", script)

    def test_renderer_reset_removes_pre_reset_notepad_backups_before_reload(self):
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory) / QA_APP_ID
            backup = profile / "notepad" / "backups" / "untitled-1.json"
            backup.parent.mkdir(parents=True)
            backup.write_text('{"content":"Total 14"}', encoding="utf-8")
            db = profile / "taomni.db"
            db.write_bytes(b"sqlite")
            session = Mock()
            session.execute.side_effect = [True, True]
            with patch.object(reset_db, "_native_profile_targets", return_value=[profile]):
                reset_db.reset_native_renderer(SimpleNamespace(), session)
            self.assertFalse((profile / "notepad").exists())
            self.assertTrue(db.exists())
            session.install_console_hook.assert_called_once()

    def test_case_renderer_resets_only_macos_cases_that_declare_reset_db(self):
        with patch.object(reset_db.platform, "system", return_value="Linux"), \
                patch.object(reset_db, "reset_native_renderer") as reset:
            self.assertIsNone(reset_db.reset_case_renderer(None, None, ["reset_db"], "/jdk21"))
            reset.assert_not_called()
        with patch.object(reset_db.platform, "system", return_value="Darwin"), \
                patch.object(reset_db, "reset_native_renderer") as reset:
            self.assertIsNone(reset_db.reset_case_renderer(None, None, [], "/jdk21"))
            self.assertGreaterEqual(reset_db.reset_case_renderer(None, None, ["reset_db"], "/jdk25"), 0)
            reset.assert_called_once_with(None, None, tooling_java_home="/jdk25")

    def test_linux_reset_removes_closed_proxy_and_ai_config_before_next_case(self):
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(native.platform, "system", return_value="Linux"):
            root = Path(directory)
            run = root / "run"
            env = native.native_isolation_env(run)
            config = Path(env["XDG_CONFIG_HOME"]) / "taomni"
            config.mkdir(parents=True)
            (config / "proxy.json").write_text('{"enabled":true,"host":"127.0.0.1","port":1}')
            (config / "ai.json").write_text('{"fully_disabled":true}')
            profile = Path(env["XDG_DATA_HOME"]) / QA_APP_ID
            profile.mkdir(parents=True)
            (profile / "taomni.db").touch()
            cache = Path(env["XDG_CACHE_HOME"]) / "taomni"
            cache.mkdir(parents=True)
            (cache / "perf-baseline.jsonl").touch()
            unrelated = Path(env["XDG_CONFIG_HOME"]) / "desktop-settings"
            unrelated.mkdir()
            personal = root / "personal" / "taomni"
            personal.mkdir(parents=True)
            (personal / "proxy.json").write_text("personal proxy")

            with patch.dict(os.environ, env):
                reset_db._reset_native(SimpleNamespace(report_root=run))

            self.assertFalse(profile.exists())
            self.assertFalse(config.exists(), "a stopped fixture proxy must not affect the next case")
            self.assertFalse(cache.exists())
            self.assertTrue(unrelated.is_dir())
            self.assertEqual((personal / "proxy.json").read_text(), "personal proxy")

    def test_symlinked_config_refuses_reset_before_deleting_any_profile(self):
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(native.platform, "system", return_value="Linux"):
            root = Path(directory)
            run = root / "run"
            env = native.native_isolation_env(run)
            config_home = Path(env["XDG_CONFIG_HOME"])
            config_home.mkdir(parents=True)
            personal = root / "personal"
            personal.mkdir()
            (personal / "proxy.json").write_text("personal proxy")
            try:
                (config_home / "taomni").symlink_to(personal, target_is_directory=True)
            except OSError as error:
                if os.name == "nt" and getattr(error, "winerror", None) == 1314:
                    self.skipTest("Windows account has no symlink privilege; POSIX CI checks this boundary")
                raise
            profile = Path(env["XDG_DATA_HOME"]) / QA_APP_ID
            profile.mkdir(parents=True)
            (profile / "taomni.db").touch()

            with patch.dict(os.environ, env):
                with self.assertRaisesRegex(RuntimeError, "symlinked QA profile"):
                    reset_db._reset_native(SimpleNamespace(report_root=run))

            self.assertTrue((profile / "taomni.db").exists())
            self.assertEqual((personal / "proxy.json").read_text(), "personal proxy")


if __name__ == "__main__":
    unittest.main()
