"""Protect production state across QA build, launch, and fixture cleanup."""
from __future__ import annotations

import contextlib
import io
import json
import os
import shutil
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import native_build
import tauri_webdriver as native
from qa_ui_auto import __main__ as cli, native_steps, runner
from qa_ui_auto.fixtures import reset_db


def recorded_binary(root: Path) -> Path:
    binary = root / "taomni"
    binary.write_bytes(b"test executable; never launched")
    native_build.identity_path(binary).write_text(json.dumps({
        "identifier": native_build.QA_APP_ID,
        "binary_sha256": native_build.binary_digest(binary),
    }), encoding="utf-8")
    return binary


class NativeBuildTest(unittest.TestCase):
    def test_build_identity_distinguishes_react_development_from_production(self):
        # NODE_ENV changes React StrictMode effect replay even when both QA
        # executables use the Rust debug profile and identical source files.
        with (
            patch.object(native_build, "source_identity", return_value="same-source"),
            patch.object(native_build, "fingerprint", return_value="same-recipe"),
            patch.object(native_build.platform, "platform", return_value="test-platform"),
            patch.object(native_build.subprocess, "check_output", return_value=b"tool-version"),
        ):
            with patch.dict(os.environ, {"NODE_ENV": "development"}):
                development = native_build.build_inputs()
            with patch.dict(os.environ, {"NODE_ENV": "production"}):
                production = native_build.build_inputs()
        self.assertNotEqual(development, production)
        self.assertEqual(development["environment"]["NODE_ENV"], "development")

    def test_build_records_exact_output_in_separate_target_for_each_os(self):
        for system, release in [("Linux", False), ("Windows", False), ("Darwin", True)]:
            with self.subTest(system=system), TemporaryDirectory() as directory:
                root = Path(directory)
                target = root / "src-tauri" / "target" / "qa-ui-auto"
                expected = target / ("release" if release else "debug") / (
                    "taomni.exe" if system == "Windows" else "taomni")
                expected_tools = [("taomni-rdp-probe", "rdp-probe")]
                if system == "Windows":
                    expected_tools.extend([
                        ("taomni-sockscap-tools", "sockscap-helper"),
                        ("taomni-vnc-key-helper", "taomni-vnc-key-helper"),
                    ])
                if system == "Darwin":
                    expected_tools.append(("taomni-sockscap-tools", "sockscap-redirector-bridge"))
                compiled_tools = []

                def compile_binary(command, *, cwd, env, check):
                    self.assertEqual(cwd, root)
                    self.assertTrue(check)
                    self.assertEqual(env["CARGO_TARGET_DIR"], str(target))
                    self.assertNotIn("TAURI_CONFIG", env)
                    if command[0] == "cargo":
                        self.assertTrue(expected.is_file())
                        package = command[command.index("--package") + 1]
                        name = command[command.index("--bin") + 1]
                        compiled_tools.append((package, name))
                        if system == "Windows" and name in {"sockscap-helper", "taomni-vnc-key-helper"}:
                            expected.with_name(f"{name}.exe").write_bytes(name.encode())
                        if system == "Darwin" and name == "sockscap-redirector-bridge":
                            expected.with_name(name).write_bytes(name.encode())
                        self.assertEqual("--release" in command, release)
                        return
                    self.assertEqual(command[command.index("--config") + 1], str(native_build.QA_CONFIG))
                    self.assertEqual("--debug" in command, not release)
                    expected.parent.mkdir(parents=True)
                    expected.write_bytes(b"new QA build")

                with (
                    patch.object(native_build, "ROOT", root),
                    # Provisioning has its own link probe; this test's run
                    # double represents only the actual QA build command.
                    patch.object(native_build, "ensure_linux_link_deps"),
                    patch.object(native_build, "build_inputs", return_value={"source_sha256": "test-source"}),
                    patch.object(native_build.platform, "system", return_value=system),
                    patch.object(native_build.shutil, "which", return_value="pnpm"),
                    patch.object(native_build.subprocess, "run", side_effect=compile_binary),
                    patch.dict(os.environ, {"TAURI_CONFIG": '{"identifier":"com.taomni.app"}'}),
                ):
                    binary = native_build.build_qa(release=release)
                self.assertEqual(binary, expected)
                self.assertEqual(compiled_tools, expected_tools)
                record = native_build.verify_identity(binary)
                self.assertEqual(record["identifier"], native_build.QA_APP_ID)
                self.assertEqual(record["platform"], system)
                if system == "Windows":
                    self.assertEqual(record["sockscap_helper_sha256"],
                                     native_build.binary_digest(binary.with_name("sockscap-helper.exe")))
                    self.assertEqual(record["vnc_key_helper_sha256"],
                                     native_build.binary_digest(binary.with_name("taomni-vnc-key-helper.exe")))
                if system == "Darwin":
                    self.assertEqual(record["redirector_bridge_sha256"],
                                     native_build.binary_digest(binary.with_name("sockscap-redirector-bridge")))

    def test_failed_rebuild_invalidates_old_authorization(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            output = root / "src-tauri" / "target" / "qa-ui-auto" / "debug"
            output.mkdir(parents=True)
            binary = recorded_binary(output)
            with (
                patch.object(native_build, "ROOT", root),
                # Fail compilation after dependency preparation so the test
                # reaches build_qa's existing identity invalidation boundary.
                patch.object(native_build, "ensure_linux_link_deps"),
                patch.object(native_build, "build_inputs", return_value={"source_sha256": "test-source"}),
                patch.object(native_build.platform, "system", return_value="Linux"),
                patch.object(native_build.shutil, "which", return_value="pnpm"),
                patch.object(native_build.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "pnpm")),
            ):
                with self.assertRaises(subprocess.CalledProcessError):
                    native_build.build_qa()
            self.assertTrue(binary.exists())
            with self.assertRaises(ValueError):
                native_build.verify_identity(binary)

    def test_missing_production_malformed_and_replaced_binaries_are_rejected(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            for record in [None, "invalid json", "[]", json.dumps({
                "identifier": "com.taomni.app",
                "binary_sha256": native_build.binary_digest(recorded_binary(root)),
            })]:
                with self.subTest(record=record):
                    binary = recorded_binary(root)
                    path = native_build.identity_path(binary)
                    if record is None:
                        path.unlink()
                    else:
                        path.write_text(record, encoding="utf-8")
                    with self.assertRaises(ValueError):
                        native_build.verify_identity(binary)
            binary = recorded_binary(root)
            binary.write_bytes(b"replaced executable")
            with self.assertRaises(ValueError):
                native_build.verify_identity(binary)


class NativeIsolationTest(unittest.TestCase):
    def test_harness_restores_environment_after_success_and_start_failure(self):
        for fails in (False, True):
            with self.subTest(fails=fails), TemporaryDirectory() as directory:
                root = Path(directory)
                binary = recorded_binary(root)
                harness = native.NativeHarness({"app": {"native_binary": str(binary)}}, root / "run")
                harness.driver = Mock()
                if fails:
                    harness.driver.start.side_effect = native.WebDriverError("start failure")
                with patch.object(native.platform, "system", return_value="Linux"), patch.dict(os.environ, {}, clear=False):
                    before = dict(os.environ)
                    try:
                        with harness:
                            self.assertEqual(os.environ["XDG_DATA_HOME"], str((root / "run" / "native-appdata").resolve()))
                            self.assertEqual(os.environ["XDG_CACHE_HOME"], str((root / "run" / "native-appcache").resolve()))
                    except native.WebDriverError:
                        if not fails:
                            raise
                    self.assertEqual(dict(os.environ), before)
                harness.driver.stop.assert_called_once()
                evidence = json.loads((root / "run" / "native-isolation.json").read_text())
                self.assertEqual(evidence["identifier"], native_build.QA_APP_ID)

    def test_windows_browser_binaries_resolve_before_app_cache_isolation(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Windows"), \
                patch.dict(os.environ, {"LOCALAPPDATA": directory}, clear=True):
            self.assertEqual(native.native_tooling_env({}), ({}, {}))
            browsers = Path(directory) / "ms-playwright"
            browsers.mkdir()
            env, evidence = native.native_tooling_env({})
            self.assertEqual(env, {"PLAYWRIGHT_BROWSERS_PATH": str(browsers)})
            self.assertNotIn(directory, str(evidence))
            os.environ["PLAYWRIGHT_BROWSERS_PATH"] = "0"
            self.assertEqual(native.native_tooling_env({}), ({}, {}))

    def test_harness_pins_configured_jdk_for_the_webdriver_application(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = recorded_binary(root)
            harness = native.NativeHarness({
                "app": {
                    "native_binary": str(binary),
                    "tooling_java_home": str(root / "jdk-21"),
                },
            }, root / "run")
            harness.driver = Mock()
            with (
                patch.object(native.platform, "system", return_value="Linux"),
                patch.dict(os.environ, {"JAVA_HOME": "old-jdk", "PATH": "system-path"}),
            ):
                with harness:
                    self.assertEqual(os.environ["JAVA_HOME"], str(root / "jdk-21"))
                    self.assertEqual(
                        os.environ["PATH"],
                        os.pathsep.join((str(root / "jdk-21" / "bin"), "system-path")),
                    )
                self.assertEqual(os.environ["JAVA_HOME"], "old-jdk")
                self.assertEqual(os.environ["PATH"], "system-path")

            evidence = json.loads((root / "run" / "native-isolation.json").read_text())
            self.assertEqual(evidence["tooling_environment"], {
                "JAVA_HOME": str(root / "jdk-21"),
                "PATH_prepend": str(root / "jdk-21" / "bin"),
            })

    def test_harness_seeds_prepared_jdk_into_run_owned_sdk_registry(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = recorded_binary(root)
            java_home = root / "jdk-21"
            java = java_home / "bin" / "java.exe"
            java.parent.mkdir(parents=True)
            java.write_bytes(b"test executable")
            harness = native.NativeHarness({
                "app": {
                    "native_binary": str(binary),
                    "tooling_java_home": str(java_home),
                },
            }, root / "run")
            harness.driver = Mock()
            probe = subprocess.CompletedProcess(
                [str(java), "-version"],
                0,
                stdout="",
                stderr='openjdk version "21.0.12.1" 2026-08-18 LTS',
            )
            with (
                patch.object(native.platform, "system", return_value="Windows"),
                patch.dict(os.environ, {"JAVA_HOME": "old-jdk", "PATH": "system-path"}),
                patch.object(native.subprocess, "run", return_value=probe),
                patch.object(native, "NativeSession") as session_factory,
            ):
                with harness:
                    harness.create_session()

            registry_path = (
                root / "run" / "native-appconfig" / native_build.QA_APP_ID
                / "taomni" / "sdk.json"
            )
            registry = json.loads(registry_path.read_text(encoding="utf-8"))
            self.assertEqual(registry["defaults"], [{
                "kind": "java",
                "sdkId": "qa-prepared-java",
            }])
            self.assertEqual(registry["installations"][0]["location"], str(java_home))
            self.assertEqual(registry["installations"][0]["version"], "21.0.12.1")
            session_factory.return_value.start.assert_called_once_with(open_files=None)

            evidence = json.loads(
                (root / "run" / "native-isolation.json").read_text(encoding="utf-8")
            )
            self.assertEqual(
                Path(evidence["tooling_sdk_registry"]["registry_path"]).resolve(),
                registry_path.resolve(),
            )

    def test_unrecorded_binary_never_starts_driver(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "production"
            binary.write_bytes(b"production")
            harness = native.NativeHarness({"app": {"native_binary": str(binary)}}, root / "run")
            harness.driver = Mock()
            with self.assertRaises(native.WebDriverError):
                harness.__enter__()
            harness.driver.start.assert_not_called()
            self.assertFalse((root / "run").exists())

    def test_reset_clears_only_qa_state_for_supported_native_platforms(self):
        qa_keys = {"NEWMOB_DATA_DIR", "NEWMOB_CONFIG_DIR", "NEWMOB_CACHE_DIR"}
        expected_keys = {
            "Linux": qa_keys | {"XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"},
            "Windows": qa_keys | {"APPDATA", "LOCALAPPDATA"},
            "Darwin": qa_keys,
        }
        for system in ("Linux", "Windows", "Darwin"):
            with self.subTest(system=system), TemporaryDirectory() as directory:
                root = Path(directory)
                with patch.object(native.platform, "system", return_value=system):
                    env = native.native_isolation_env(root / "run")
                    self.assertEqual(set(env), expected_keys[system])
                    if system == "Linux":
                        for kind in ("DATA", "CONFIG", "CACHE"):
                            self.assertEqual(env[f"NEWMOB_{kind}_DIR"], env[f"XDG_{kind}_HOME"])
                    run_root = (root / "run").resolve()
                    self.assertTrue(all(Path(value).is_relative_to(run_root)
                                        for value in env.values()))
                    keep = []
                    for value in set(env.values()):
                        for app_id in (native_build.QA_APP_ID, "com.taomni.app"):
                            data = Path(value) / app_id
                            data.mkdir(parents=True, exist_ok=True)
                            (data / "taomni.db").write_bytes(b"keep production")
                            if app_id == "com.taomni.app":
                                keep.append(data / "taomni.db")
                    # An unrelated directory (a stale operator override, a
                    # production profile) must never be touched.
                    legacy = root / "legacy-user-directory" / native_build.QA_APP_ID
                    legacy.mkdir(parents=True)
                    (legacy / "taomni.db").write_bytes(b"untouched legacy")
                    with patch.dict(os.environ, env):
                        reset_db._reset_native(SimpleNamespace(report_root=root / "run"))
                    for path in keep:
                        self.assertEqual(path.read_bytes(), b"keep production")
                    self.assertEqual((legacy / "taomni.db").read_bytes(),
                                     b"untouched legacy")
                    for value in set(env.values()):
                        self.assertFalse((Path(value) / native_build.QA_APP_ID).exists())

    def test_reset_refuses_a_missing_windows_debug_override(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Windows"):
            root = Path(directory)
            env = native.native_isolation_env(root / "run")
            partial = {key: value for key, value in env.items() if key != "NEWMOB_DATA_DIR"}
            with patch.dict(os.environ, partial):
                os.environ.pop("NEWMOB_DATA_DIR", None)
                with self.assertRaises(RuntimeError):
                    reset_db._reset_native(SimpleNamespace(report_root=root / "run"))

    def test_reset_retries_a_transient_windows_webview_profile_lock(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Windows"):
            root = Path(directory)
            env = native.native_isolation_env(root / "run")
            profile = Path(env["NEWMOB_DATA_DIR"]) / native_build.QA_APP_ID
            profile.mkdir(parents=True)
            (profile / "chrome_debug.log").write_text("locked", encoding="utf-8")
            real_rmtree = shutil.rmtree
            attempts = 0

            def transient_lock(path):
                nonlocal attempts
                attempts += 1
                if attempts == 1:
                    raise PermissionError("WebView2 is still closing")
                return real_rmtree(path)

            with (
                patch.dict(os.environ, env),
                patch.object(reset_db.shutil, "rmtree", side_effect=transient_lock),
                patch.object(reset_db.time, "sleep"),
            ):
                reset_db._reset_native(SimpleNamespace(report_root=root / "run"))

            self.assertEqual(attempts, 2)
            self.assertFalse(profile.exists())

    def test_reset_retries_windows_profile_mutation_errors(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Windows"):
            root = Path(directory)
            env = native.native_isolation_env(root / "run")
            profile = Path(env["NEWMOB_DATA_DIR"]) / native_build.QA_APP_ID
            profile.mkdir(parents=True)
            (profile / "DIPS-wal").write_text("closing", encoding="utf-8")
            real_rmtree = shutil.rmtree
            attempts = 0

            class WinError(OSError):
                def __init__(self, code):
                    super().__init__(f"[WinError {code}] transient profile mutation")
                    self.winerror = code

            def transient_mutation(path):
                nonlocal attempts
                attempts += 1
                if attempts == 1:
                    raise FileNotFoundError("DIPS-wal disappeared during cleanup")
                if attempts == 2:
                    raise WinError(145)
                return real_rmtree(path)

            with (
                patch.dict(os.environ, env),
                patch.object(reset_db.shutil, "rmtree", side_effect=transient_mutation),
                patch.object(reset_db.time, "sleep"),
            ):
                reset_db._reset_native(SimpleNamespace(report_root=root / "run"))

            self.assertEqual(attempts, 3)
            self.assertFalse(profile.exists())

    def test_reset_refuses_missing_or_wrong_run_environment(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Linux"):
            with self.assertRaises(RuntimeError):
                reset_db._reset_native(SimpleNamespace())
            with patch.dict(os.environ, {"XDG_DATA_HOME": directory}):
                with self.assertRaises(RuntimeError):
                    reset_db._reset_native(SimpleNamespace(report_root=Path(directory) / "run"))

    @unittest.skipIf(os.name == "nt", "symlink creation requires extra Windows privileges")
    def test_reset_rejects_symlink_escape_before_any_cleanup(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Linux"):
            root = Path(directory)
            outside = root / "production"
            outside.mkdir()
            (outside / "taomni.db").write_bytes(b"production")
            env = native.native_isolation_env(root / "run")
            for value in set(env.values()):
                profile = Path(value) / native_build.QA_APP_ID
                profile.parent.mkdir(parents=True)
                if value == env["XDG_CACHE_HOME"]:
                    profile.symlink_to(outside, target_is_directory=True)
                else:
                    profile.mkdir()
            with patch.dict(os.environ, env), self.assertRaises(native.WebDriverError):
                reset_db._reset_native(SimpleNamespace(report_root=root / "run"))
            self.assertEqual((outside / "taomni.db").read_bytes(), b"production")
            self.assertTrue((Path(env["XDG_DATA_HOME"]) / native_build.QA_APP_ID).is_dir())

    @unittest.skipUnless(os.name == "posix", "X11 activation test")
    def test_x11_activation_uses_exact_qa_executable_despite_product_name(self):
        qa_binary = Path("/test/qa/taomni")
        real_resolve = Path.resolve

        def resolve(path, *args, **kwargs):
            if path.as_posix() == "/proc/101/exe":
                return real_resolve(qa_binary)
            if path.as_posix() == "/proc/102/exe":
                return real_resolve(Path("/test/production/taomni"))
            return real_resolve(path, *args, **kwargs)

        outputs = [
            "_NET_CLIENT_LIST_STACKING(WINDOW): window id # 0x1, 0x2",
            'WM_CLASS(STRING) = "taomni", "Taomni"\n_NET_WM_PID(CARDINAL) = 102',
            'WM_CLASS(STRING) = "taomni-qa", "Taomni QA"\n_NET_WM_PID(CARDINAL) = 101',
            "_NET_ACTIVE_WINDOW(WINDOW): window id # 0x1",
            "",  # Keyboard focus was transferred to this same owned window.
            "1",  # xdotool reports the X server's focused window in decimal.
        ]
        with patch.object(native_steps, "_command_output", side_effect=outputs), patch.object(Path, "resolve", resolve):
            window, identity = native_steps._activate_x11_application(qa_binary)
        self.assertEqual(window, "0x1")
        self.assertIn("Taomni QA", identity)

    def test_macos_webdriver_uses_run_owned_roots_without_changing_home(self):
        with TemporaryDirectory() as directory, patch.object(native.platform, "system", return_value="Darwin"):
            before = dict(os.environ)
            env = native.native_isolation_env(Path(directory))
            self.assertEqual(set(env), {"NEWMOB_DATA_DIR", "NEWMOB_CONFIG_DIR", "NEWMOB_CACHE_DIR"})
            self.assertTrue(all(Path(value).is_relative_to(Path(directory).resolve()) for value in env.values()))
            self.assertEqual(dict(os.environ), before)

    def test_driver_rejects_external_listener_without_spawning(self):
        with TemporaryDirectory() as directory:
            driver = native.TauriDriverProcess({}, Path(directory))
            with patch.object(native, "_tcp_ok", return_value=True), patch.object(native.subprocess, "Popen") as spawn:
                with self.assertRaises(native.WebDriverError):
                    driver.start()
                spawn.assert_not_called()

    def test_driver_uses_configured_free_ports(self):
        with TemporaryDirectory() as directory:
            driver = native.TauriDriverProcess({"webdriver": {"port": 4450, "native_port": 4451}}, Path(directory))
            proc = Mock()
            proc.poll.return_value = None
            with patch.object(native.platform, "system", return_value="Linux"), patch.object(native, "_tcp_ok", side_effect=[False, False, True, True]), patch.object(native.subprocess, "Popen", return_value=proc) as spawn, patch("native_process_group.stop_owned_process_group") as stop_group:
                driver.start()
                self.assertEqual(spawn.call_args.args[0], ["tauri-driver", "--port", "4450", "--native-port", "4451"])
                self.assertTrue(spawn.call_args.kwargs["start_new_session"])
                driver.stop()
                stop_group.assert_called_once_with(proc)

    def test_macos_driver_restarts_after_previous_qa_app_exits(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = recorded_binary(root)
            driver = native.TauriDriverProcess(
                {"app": {"native_binary": str(binary)}, "webdriver": {"port": 4450}},
                root / "run",
            )
            dead_proc = Mock()
            dead_proc.poll.return_value = 0
            driver.proc = dead_proc
            with patch.object(native.platform, "system", return_value="Darwin"), \
                 patch.object(native, "_tcp_ok", return_value=False), \
                 patch.object(driver, "start") as start:
                driver.ensure_running()
            start.assert_called_once_with()

    def test_macos_driver_restarts_after_session_close_marker(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = recorded_binary(root)
            driver = native.TauriDriverProcess(
                {"app": {"native_binary": str(binary)}, "webdriver": {"port": 4450}},
                root / "run",
            )
            live_proc = Mock()
            live_proc.poll.return_value = None
            driver.proc = live_proc
            with patch.object(native.platform, "system", return_value="Darwin"), \
                 patch.object(native, "_tcp_ok", return_value=False), \
                 patch.object(driver, "start") as start:
                driver.mark_session_closed()
                driver.ensure_running()
            live_proc.terminate.assert_called_once_with()
            start.assert_called_once_with()

    def test_windows_failed_delete_stops_only_owned_tree_before_restarting(self):
        with TemporaryDirectory() as directory:
            driver = native.TauriDriverProcess({}, Path(directory))
            process = Mock(pid=31415)
            process.poll.return_value = None
            replacement = Mock(pid=27182)
            replacement.poll.return_value = None
            driver.proc = process
            session = native.NativeSession(driver.url, driver.application, driver.mark_session_closed)
            session.session_id = "lost-session"
            session.request = Mock(side_effect=native.WebDriverError("no such session"))
            with patch.object(native.platform, "system", return_value="Windows"), \
                 patch.object(native.subprocess, "run", return_value=Mock(returncode=0)) as kill, \
                 patch.object(native, "_tcp_ok", return_value=False), \
                 patch.object(driver, "start", side_effect=lambda: setattr(driver, "proc", replacement)) as start, \
                 patch("native_windows_integrity.ensure_medium_driver_tree") as integrity:
                with self.assertRaisesRegex(native.WebDriverError, "no such session"):
                    session.close()
                kill.assert_called_once_with(
                    ["taskkill", "/PID", "31415", "/T", "/F"],
                    capture_output=True, text=True, timeout=20,
                    **({"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}),
                )
                process.wait.assert_called_once_with(timeout=5)
                self.assertIsNone(driver.proc)
                integrity.assert_not_called()
                driver.ensure_running()
                start.assert_called_once_with()
                self.assertIs(driver.proc, replacement)
                integrity.assert_called_once_with(replacement.pid)
                kill.assert_called_once()

    def test_windows_tree_cleanup_failure_is_observable_and_retriable(self):
        with TemporaryDirectory() as directory:
            driver = native.TauriDriverProcess({}, Path(directory))
            driver.proc = Mock(pid=31415)
            driver.proc.poll.return_value = None
            with patch.object(native.platform, "system", return_value="Windows"), \
                 patch.object(native.subprocess, "run", return_value=Mock(returncode=1, stderr="denied")):
                with self.assertRaisesRegex(native.WebDriverError, "owned native driver tree"):
                    driver.mark_session_closed()
            self.assertIsNotNone(driver.proc)
            self.assertTrue(driver._restart_required)

    def test_native_run_stops_darwin_app_before_fixtures(self):
        # reset_db deletes the run-owned profile tree. On macOS the QA app
        # itself is the driver child and is already alive for the run's
        # first case; deleting its profile from underneath live SQLite
        # handles makes later writes fail with SQLITE_READONLY. The runner
        # must stop the app before fixtures run (create_session restarts
        # it). Linux/Windows keep tauri-driver up: it spawns the app per
        # session after fixtures, so no stop is issued there.
        for system, expect_stop in (("Darwin", True), ("Linux", False)):
            with self.subTest(system=system), TemporaryDirectory() as directory:
                root = Path(directory)
                order: list[str] = []
                harness = Mock()
                harness.driver = Mock()
                harness.driver.stop.side_effect = lambda: order.append("driver.stop")
                harness.__enter__ = Mock(return_value=harness)
                harness.__exit__ = Mock(return_value=False)
                fixture = Mock()
                fixture.setup.side_effect = lambda ctx: order.append("fixture.setup")
                session = Mock()
                session.console_entries.return_value = []
                harness.create_session.side_effect = (
                    lambda **_: (order.append("create_session"), session)[1]
                )
                case = SimpleNamespace(
                    id="TC-RESET-ORDER", title="reset ordering probe", tags=[],
                    covers=[], modes=["native"], native_platforms=[],
                    fixtures=["reset_db"], timeout_sec=60, skip=None,
                    steps=[{"wait": 0.01}],
                )
                with (
                    patch.object(runner.platform, "system", return_value=system),
                    patch("tauri_webdriver.NativeHarness", return_value=harness),
                    patch.object(runner, "get_fixture", return_value=fixture),
                    patch("qa_ui_auto.native_steps.run_native_step", return_value="ok"),
                    patch("qa_ui_auto.native_steps.NativeStepContext"),
                    patch.object(runner, "_jdtls_pids", return_value=set()),
                    patch.object(runner, "_matching_pids", return_value=set()),
                    patch.object(runner, "_reap_orphaned_jdtls", return_value={}),
                    patch.object(runner, "_reap_lingering_qa_apps", return_value={}),
                    patch.object(reset_db, "reset_native_renderer"),
                ):
                    results = runner._native_run(
                        [case],
                        {"app": {"base_url": "http://127.0.0.1:5000", "mode": "native"}},
                        {},
                        root,
                        False,
                    )
                self.assertEqual(results[0]["status"], "passed", results[0])
                self.assertIn("fixture.setup", order)
                self.assertIn("create_session", order)
                self.assertLess(order.index("fixture.setup"), order.index("create_session"))
                if expect_stop:
                    self.assertIn("driver.stop", order)
                    self.assertLess(order.index("driver.stop"), order.index("fixture.setup"))
                else:
                    self.assertNotIn("driver.stop", order)


class RoutineEntryTest(unittest.TestCase):
    def test_run_defaults_browser_and_forwards_explicit_modes(self):
        for flags, expected in [
            (["--filter", "TC-001"], ["--filter", "TC-001", "--mode", "browser"]),
            (["--mode", "native"], ["--mode", "native"]),
            (["--mode=browser"], ["--mode=browser"]),
            (["--mode", "browser"], ["--mode", "browser"]),
        ]:
            with self.subTest(flags=flags), patch.object(runner, "main", return_value=1) as run:
                self.assertEqual(cli.main(["run", *flags]), 1)
                run.assert_called_once_with(expected)

    def test_audit_passes_through_flags_and_exit_code(self):
        from qa_ui_auto import audit
        with patch.object(audit, "main", return_value=2) as run:
            self.assertEqual(cli.main(["audit", "--gate", "--json"]), 2)
            run.assert_called_once_with(["--gate", "--json"])

    def test_real_runner_rejects_unrecorded_native_before_fixtures(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            cases = root / "cases"
            cases.mkdir()
            (cases / "TC-001.testcase.yaml").write_text(
                'id: TC-001\ntitle: Native isolation\nmodes: [native]\nfixtures: [reset_db]\nsteps:\n  - wait_for: "[data-testid=welcome-panel]"\n',
                encoding="utf-8",
            )
            config = root / "config.yaml"
            config.write_text(json.dumps({"app": {"native_binary": str(root / "unrecorded")},
                                          "report": {"dir": str(root / "reports")}}), encoding="utf-8")
            before = dict(os.environ)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()), patch.object(reset_db, "_reset_native") as reset:
                self.assertEqual(cli.main(["run", "--mode", "native", "--cases", str(cases), "--config", str(config)]), 2)
                reset.assert_not_called()
            self.assertEqual(dict(os.environ), before)


class JdtlsReapTest(unittest.TestCase):
    """ED-FOLLOW-002: per-case teardown reaps exactly the spawned jdtls JVMs."""

    def make_proc(self, root: Path, entries: dict[int, str]) -> Path:
        proc = root / "proc"
        for pid, cmdline in entries.items():
            piddir = proc / str(pid)
            piddir.mkdir(parents=True)
            (piddir / "cmdline").write_bytes(cmdline.replace(" ", "\0").encode())
        return proc

    def test_snapshot_finds_only_jdtls_and_skips_foreign_or_gone_pids(self):
        with TemporaryDirectory() as directory:
            proc = self.make_proc(Path(directory), {
                101: "java -Declipse.application=org.eclipse.jdt.ls.core.id1 -data /tmp/x",
                102: "/usr/bin/python runner.py",
                103: "java -jar /opt/other.jar",
            })
            self.assertEqual(runner._jdtls_pids(proc), {101})
            self.assertEqual(runner._jdtls_pids(Path(directory) / "missing"), set())

    @patch("signal.SIGKILL", new=9, create=True)
    def test_reap_signals_only_new_pids_then_escalates_and_never_raises(self):
        # This synthetic /proc + injected kill test models Linux on every host.
        import signal as signal_module

        with TemporaryDirectory() as directory:
            root = Path(directory)
            proc = self.make_proc(root, {
                101: "java -Declipse.application=org.eclipse.jdt.ls.core.id1",
                102: "java -Declipse.application=org.eclipse.jdt.ls.core.id1",
                103: "java -Declipse.application=org.eclipse.jdt.ls.core.id1",
            })
            before = {101}  # operator's own IDE: never touched
            signals: list[tuple[int, int]] = []

            def fake_kill(pid: int, sig: int) -> None:
                signals.append((pid, sig))
                if pid == 102 and sig == signal_module.SIGTERM:
                    # 102 exits on TERM: its pid dir vanishes.
                    import shutil
                    shutil.rmtree(proc / "102")
                if pid == 103:
                    # 103 ignores every signal: it survives.
                    return
                if pid == 101:
                    raise AssertionError("pre-existing pid must never be signalled")

            result = runner._reap_orphaned_jdtls(before, term_timeout=0.05, kill_timeout=0.05,
                                                 proc_root=proc, kill=fake_kill)
            terms = [pid for pid, sig in signals if sig == signal_module.SIGTERM]
            kills = [pid for pid, sig in signals if sig == signal_module.SIGKILL]
            self.assertEqual(sorted(terms), [102, 103])
            self.assertEqual(kills, [103])
            self.assertEqual(result, {"reaped": [102], "surviving": [103]})

    def test_reap_skips_pid_reuse_and_tolerates_kill_errors(self):
        import signal as signal_module

        with TemporaryDirectory() as directory:
            proc = self.make_proc(Path(directory), {
                201: "java -Declipse.application=org.eclipse.jdt.ls.core.id1",
            })
            # The pid is recycled by an unrelated process before teardown.
            (proc / "201" / "cmdline").write_bytes(b"/usr/bin/python\0other\0")
            signals: list[tuple[int, int]] = []
            result = runner._reap_orphaned_jdtls(set(), term_timeout=0.01, kill_timeout=0.01,
                                                 proc_root=proc,
                                                 kill=lambda pid, sig: signals.append((pid, sig)))
            self.assertEqual(signals, [])
            self.assertEqual(result, {"reaped": [], "surviving": []})

            def dying_kill(pid: int, sig: int) -> None:
                raise ProcessLookupError("already gone")

            (proc / "201" / "cmdline").write_bytes(b"java -Declipse.application=org.eclipse.jdt.ls.core.id1\0")
            result = runner._reap_orphaned_jdtls(set(), term_timeout=0.01, kill_timeout=0.01,
                                                 proc_root=proc, kill=dying_kill)
            self.assertEqual(result, {"reaped": [], "surviving": []})


class QaAppReapTest(unittest.TestCase):
    """ED-FOLLOW-004: per-case teardown reaps a lingering QA app, never anything else."""

    def make_proc(self, root: Path, entries: dict[int, str]) -> Path:
        proc = root / "proc"
        for pid, cmdline in entries.items():
            piddir = proc / str(pid)
            piddir.mkdir(parents=True)
            (piddir / "cmdline").write_bytes(cmdline.replace(" ", "\0").encode())
        return proc

    def test_reaps_only_qa_build_binaries_spawned_after_baseline(self):
        import signal as signal_module

        with TemporaryDirectory() as directory:
            proc = self.make_proc(Path(directory), {
                301: "/data/repo/src-tauri/target/qa-ui-auto/debug/taomni",
                302: "/usr/bin/taomni",
                303: "/data/repo/src-tauri/target/debug/taomni",
                304: "/data/repo/src-tauri/target/qa-ui-auto/release/taomni --flag",
            })
            before = {301}  # e.g. a previous case's app still winding down: untouched
            signals: list[tuple[int, int]] = []

            def fake_kill(pid: int, sig: int) -> None:
                signals.append((pid, sig))
                if sig == signal_module.SIGTERM:
                    import shutil
                    shutil.rmtree(proc / str(pid))

            result = runner._reap_lingering_qa_apps(before, term_timeout=0.05, kill_timeout=0.05,
                                                    proc_root=proc, kill=fake_kill)
            terms = [pid for pid, sig in signals if sig == signal_module.SIGTERM]
            self.assertEqual(terms, [304])
            self.assertEqual(result, {"reaped": [304], "surviving": []})

    @patch("signal.SIGKILL", new=9, create=True)
    def test_never_raises_and_reports_survivors(self):
        with TemporaryDirectory() as directory:
            proc = self.make_proc(Path(directory), {
                401: "/data/repo/src-tauri/target/qa-ui-auto/debug/taomni",
            })

            def stubborn_kill(pid: int, sig: int) -> None:
                return None

            result = runner._reap_lingering_qa_apps(set(), term_timeout=0.01, kill_timeout=0.01,
                                                    proc_root=proc, kill=stubborn_kill)
            self.assertEqual(result, {"reaped": [], "surviving": [401]})


if __name__ == "__main__":
    unittest.main()
