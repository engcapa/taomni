"""Exercise the Windows launch sites without starting processes or using a desktop."""
from __future__ import annotations

import base64
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import background_job
import ci_services
from ci_live_shards import GitHubArtifacts
from installed_windows_store import controls
import tauri_webdriver
from qa_ui_auto import file_dialog, folder_dialog, host_clipboard, native_diagnostics
from qa_ui_auto import module_vnc_key_observation, provenance, sockscap_windows_observation
from qa_ui_auto.console_process import console_kwargs, logged_console_kwargs
from qa_ui_auto.fixtures import explorer_index_probe, rdp_audio_required, system_rdp_running
from qa_ui_auto.legacy_install import windows_install
from qa_ui_auto.native_steps import NativeStepContext, _do_fill
from qa_ui_auto.rdp_helpers import mstsc
from qa_ui_auto.rdp_steps import _do_host_clipboard, host_screenshot


NO_WINDOW = 0x08000000
NEW_CONSOLE = 0x10
DETACHED = 0x08


def clipboard_text(text):
    data = base64.b64encode((text + "\0").encode("utf-16-le"))
    return subprocess.CompletedProcess([], 0, data, b"")


class ConsoleLaunchTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory(prefix="qa console ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        # The same contracts also run on non-Windows hosts. Do not change
        # os.name: it would switch the platform-specific pathlib implementation.
        self.enterContext(patch("sys.platform", "win32"))
        self.enterContext(patch.multiple(subprocess, create=True, CREATE_NO_WINDOW=NO_WINDOW,
                                         CREATE_NEW_CONSOLE=NEW_CONSOLE, DETACHED_PROCESS=DETACHED))

    def assert_quiet(self, invocation):
        self.assertEqual(invocation.kwargs.get("creationflags"), NO_WINDOW)
        self.assertFalse(invocation.kwargs.get("shell"))

    def test_wmi_and_launcher_are_independently_quiet(self):
        wrapper = self.root / "monitor's job.cmd"
        with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, "12345\n", "")) as run:
            self.assertEqual(background_job._start_windows(wrapper, self.root), 12345)
        run.assert_called_once()
        call = run.call_args
        self.assert_quiet(call)
        self.assertTrue(call.kwargs["capture_output"])
        self.assertEqual(call.kwargs["env"]["QA_BG_CWD"], str(self.root))
        self.assertEqual(call.kwargs["env"]["QA_BG_CMD"], f'cmd.exe /d /s /c ""{wrapper}""')
        script = call.args[0][-1]
        self.assertNotIn(str(wrapper), script)
        self.assertIn("Win32_ProcessStartup", script)
        self.assertIn("-ClientOnly", script)
        self.assertRegex(script, r"ShowWindow\s*=\s*\[uint16\]0\b")
        self.assertRegex(script, r"ProcessStartupInformation\s*=\s*\$startup\b")
        self.assertIn("$p.ReturnValue", script)
        self.assertIn("$p.ProcessId", script)

    def test_wmi_failure_never_falls_back_to_a_visible_or_duplicate_launch(self):
        for code, output, error in [(1, "", "WMI launch failed"), (0, "not a PID", "no pid")]:
            result = subprocess.CompletedProcess([], code, output, "failure")
            with self.subTest(code=code), patch("subprocess.run", return_value=result) as run:
                with self.assertRaisesRegex(SystemExit, error):
                    background_job._start_windows(self.root / "one.cmd", self.root)
                run.assert_called_once()
                self.assert_quiet(run.call_args)

    def test_stop_only_targets_the_owned_tree(self):
        with patch.object(background_job.os, "name", "nt"), patch("subprocess.run") as run:
            background_job._stop(12345, 0)
        run.assert_called_once()
        self.assertEqual(run.call_args.args[0], ["taskkill", "/PID", "12345", "/T", "/F"])
        self.assert_quiet(run.call_args)

    def test_monitor_reads_and_downloads_without_console(self):
        client = GitHubArtifacts("fixture/example", "1")
        replies = [subprocess.CompletedProcess([], 0, b'HTTP/2 200 OK\r\n\r\n{"status":"completed"}'),
                   subprocess.CompletedProcess([], 0, b"\x00\xffarchive")]
        with patch("subprocess.run", side_effect=replies) as run, patch("ci_live_shards.extract_archive") as extract:
            self.assertEqual(client.run_status(), "completed")
            client.download({"id": 42}, self.root)
            extract.assert_called_once_with(b"\x00\xffarchive", self.root)
        self.assertEqual([c.kwargs["timeout"] for c in run.call_args_list], [120, 180])
        for call in run.call_args_list:
            self.assertEqual(call.args[0][:2], ["gh", "api"])
            self.assert_quiet(call)

    def test_driver_and_cleanup_keep_their_owner_and_logs(self):
        cfg = {"webdriver": {"native_driver": "msedgedriver.exe", "port": 7101, "native_port": 7102}}
        driver = tauri_webdriver.TauriDriverProcess(cfg, self.root)
        with patch("platform.system", return_value="Windows"), \
                patch("tauri_webdriver._tcp_ok", side_effect=[False, False, True, True]), \
                patch("subprocess.Popen") as launch, patch("subprocess.run") as stop:
            launch.return_value.pid = 7123
            launch.return_value.poll.return_value = None
            stop.return_value.returncode = 0
            driver.start()
            self.assertIs(driver.proc, launch.return_value)
            driver.stop()
        self.assert_quiet(launch.call_args)
        self.assertEqual(launch.call_args.args[0][-2:], ["--native-driver", "msedgedriver.exe"])
        for stream in ("stdout", "stderr"):
            self.assertEqual(Path(launch.call_args.kwargs[stream].name).parent, self.root)
        self.assert_quiet(stop.call_args)
        self.assertEqual(stop.call_args.args[0], ["taskkill", "/PID", "7123", "/T", "/F"])
        launch.return_value.wait.assert_called_once_with(timeout=5)
        self.assertIsNone(driver.proc)

    def test_cli_helpers_preserve_binary_output_and_redirected_build_logs(self):
        with patch("subprocess.check_output", return_value=b"b\x00a\x00") as git:
            self.assertEqual(provenance.repository_files(self.root), ["a", "b"])
            self.assert_quiet(git.call_args)
        with patch("os.isatty", return_value=False):
            self.assertEqual(logged_console_kwargs(), {"creationflags": NO_WINDOW, "stdout": 1, "stderr": 2})
            with patch("sys.stdout", None), patch("sys.stderr", None):
                self.assertEqual(logged_console_kwargs(), {"creationflags": NO_WINDOW,
                                 "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL})
        with patch("os.isatty", return_value=True):
            self.assertEqual(logged_console_kwargs(), {})

    def test_paste_protects_both_clipboard_operations_before_the_chord(self):
        text = "Explorer paste control 中文\n"
        ctx = NativeStepContext(Mock(application="qa.exe", transport="WebDriver"), self.root, {})
        ctx.session.execute.return_value = True
        ctx.session.request.return_value = {"title": "QA editor", "width": 800, "height": 600}
        receipt = {"pid": 7, "window": 28, "focusedChild": 32, "transport": "Windows OS Ctrl+V",
                   "osInputsAccepted": 4}
        replies = [subprocess.CompletedProcess([], 0, b"", b""), clipboard_text(text),
                   subprocess.CompletedProcess([], 0, json.dumps(receipt), "")]
        with patch.object(host_clipboard, "SYSTEM", "Windows"), patch("platform.system", return_value="Windows"), \
                patch("shutil.which", return_value="powershell.exe"), patch("subprocess.run", side_effect=replies) as run:
            _do_fill(ctx, {"selector": ".cm-content", "method": "paste", "value": text})
        write, read, chord = run.call_args_list
        self.assertEqual(base64.b64decode(write.kwargs["env"]["QA_CLIP_ARG"]).decode(), text)
        self.assertIn("GetClipboardData", read.args[0][-1])
        self.assertEqual(chord.kwargs["env"]["QA_EDIT_KEY"], "v")
        for call in (write, read, chord):
            self.assertIn("-STA", call.args[0])
            self.assert_quiet(call)
        record = json.loads((self.root / "native-paste.jsonl").read_text(encoding="utf-8"))
        self.assertTrue(record["trustedKeydown"])

    def test_every_clipboard_retry_is_quiet(self):
        replies = [clipboard_text(value) for value in ("old", "old", "QA")]
        with patch.object(host_clipboard, "SYSTEM", "Windows"), patch("shutil.which", return_value="powershell.exe"), \
                patch("qa_ui_auto.rdp_steps.time.sleep"), patch("subprocess.run", side_effect=replies) as run:
            _do_host_clipboard(NativeStepContext(Mock(), self.root, {}),
                               {"action": "assert", "kind": "text", "equals": "QA"})
        self.assertEqual(run.call_count, 3)
        for call in run.call_args_list:
            self.assert_quiet(call)

    def test_only_the_picker_helper_needs_a_console_option(self):
        ctx = NativeStepContext(SimpleNamespace(application="qa.exe"), self.root, {})
        result = subprocess.CompletedProcess([], 0, '{"pid": 123}', "chooser log")
        with patch("platform.system", return_value="Windows"), patch("shutil.which", return_value="pwsh.exe"), \
                patch("subprocess.run", return_value=result) as run:
            folder_dialog.run_folder_dialog(ctx, {"action": "cancel"})
            file_dialog.run(ctx, {"action": "cancel", "kind": "open"})
        self.assertEqual(run.call_count, 2)
        for call in run.call_args_list:
            self.assertEqual(call.args[0][0], "pwsh.exe")
            self.assertEqual(call.kwargs["encoding"], "utf-8")
            self.assertEqual(call.kwargs["env"]["QA_PICKER_ACTION"], "cancel")
            self.assert_quiet(call)
        self.assertEqual((self.root / "native-file-dialog-0.log").read_text(), "chooser log")

    def test_process_observers_keep_checked_output_and_diagnostics_keep_timeouts(self):
        with patch("subprocess.check_output", return_value='[{"ProcessId": 123}]') as check:
            for observe in (module_vnc_key_observation.process_rows, sockscap_windows_observation.running_images):
                with self.subTest(observer=observe.__name__):
                    self.assertEqual(observe(), [{"ProcessId": 123}])
                    self.assert_quiet(check.call_args)
        with patch("subprocess.run", side_effect=subprocess.TimeoutExpired("pwsh", 5)) as run:
            native_diagnostics._run_windows_diagnostic(self.root, "desktop", "fixture")
        self.assert_quiet(run.call_args)
        errors = json.loads((self.root / "windows-diagnostics-errors.json").read_text())
        self.assertEqual(errors[0]["diagnostic"], "desktop")

    def test_installers_stay_unchanged_and_both_inspection_attempts_are_quiet(self):
        (self.root / "taomni.exe").touch()
        metadata = b'{"productVersion":"1.0.0","signatureStatus":"fixture"}'
        replies = [subprocess.CompletedProcess([], 0, b"", b""), subprocess.TimeoutExpired("powershell", 30),
                   subprocess.CompletedProcess([], 0, metadata, b"")]
        with patch("subprocess.run", side_effect=replies) as run:
            _, observed = windows_install(Path("test.msi"), self.root, self.root, version="1.0.0")
        self.assertEqual(observed["signatureStatus"], "fixture")
        install, inspect, retry = run.call_args_list
        self.assertEqual(install.args[0][0], "msiexec.exe")
        self.assertNotIn("creationflags", install.kwargs)
        self.assert_quiet(inspect)
        self.assert_quiet(retry)
        self.assertEqual([inspect.kwargs["timeout"], retry.kwargs["timeout"]], [30, 90])

    def test_uia_keeps_its_stdin_and_application_owner(self):
        owner = Mock(pid=42)
        owner.poll.return_value = None
        result = subprocess.CompletedProcess([], 0, '{"phase":"open-store","ownerPid":42}', "")
        with patch("subprocess.run", return_value=result) as run:
            response = controls(owner, "open-store", self.root, value="中文")
        self.assertEqual(response["ownerPid"], owner.pid)
        self.assert_quiet(run.call_args)
        self.assertNotIn("stdin", run.call_args.kwargs)
        self.assertEqual(json.loads(run.call_args.kwargs["input"]), {"value": "中文"})

    def test_windows_services_and_index_probe_keep_output_contracts(self):
        indexed = self.root / "entry.lnk"
        indexed.touch()
        replies = [subprocess.CompletedProcess([], 0, "ready\n", ""),
                   subprocess.CompletedProcess([], 0, (str(indexed) + "\0").encode(), b""),
                   subprocess.CompletedProcess([], 0, '{"status":"Running","port":12345}', ""),
                   subprocess.CompletedProcess([], 0, '{"devices":["fixture"]}', ""),
                   subprocess.CompletedProcess([], 0, '{"previous":{"fixture":null}}', ""),
                   subprocess.CompletedProcess([], 0, "", "")]
        ctx = SimpleNamespace(env={}, values={})
        with patch("platform.system", return_value="Windows"), patch.object(rdp_audio_required, "_MIC_CONSENT_PREVIOUS", {}), \
                patch.dict("os.environ", SystemRoot=str(self.root), GITHUB_ACTIONS="true"), \
                patch("subprocess.run", side_effect=replies) as run:
            self.assertEqual(ci_services.powershell("fixture"), "ready")
            self.assertEqual(explorer_index_probe.system_index_target()[:2], ("windowsSearch", indexed))
            system_rdp_running.setup(ctx)
            self.assertEqual(ctx.env["QA_SYSTEM_RDP_PORT"], "12345")
            self.assertIn("fixture", rdp_audio_required._windows(ctx))
            rdp_audio_required._restore_windows_microphone_consent()
        self.assertEqual(run.call_count, len(replies))
        for call in run.call_args_list:
            self.assert_quiet(call)

    def test_mstsc_screenshots_and_diagnostics_keep_the_owned_target(self):
        path = self.root / "owned.png"
        owner = Mock(pid=42)
        result = subprocess.CompletedProcess([], 0, "{}", "")
        with patch("platform.system", return_value="Windows"), patch("subprocess.run", return_value=result) as run:
            mstsc.capture_window(owner.pid, path, expect_pattern=True)
            mstsc.diagnose(owner, self.root)
            with patch.dict("os.environ", QA_MSTSC_CDB=""), patch.object(mstsc.shutil, "which") as lookup:
                mstsc.crash_diagnostics(owner, self.root)
                lookup.assert_not_called()
            self.assertIn("failed", host_screenshot(path))  # no file was produced
        capture, window, crash, desktop = run.call_args_list
        for call in (capture, window, crash):
            self.assertEqual(call.kwargs["env"]["QA_MSTSC_PID"], "42")
            self.assert_quiet(call)
        self.assertEqual(capture.kwargs["env"]["QA_MSTSC_PATTERN"], "true")
        self.assertEqual(capture.kwargs["env"]["QA_MSTSC_CAPTURE"], str(path))
        self.assert_quiet(desktop)

    def test_debugger_only_receives_owned_dumps(self):
        folder = self.root / "mstsc-crash"
        folder.mkdir()
        owned = folder / "mstsc.exe.42.dmp"
        owned.touch()
        (folder / "mstsc.exe.43.dmp").touch()
        result = subprocess.CompletedProcess([], 0, "{}", "")
        with patch.dict("os.environ", QA_MSTSC_CDB=""), \
                patch.object(mstsc.shutil, "which", return_value="fixture-cdb") as lookup, \
                patch("subprocess.run", return_value=result) as run:
            mstsc.crash_diagnostics(Mock(pid=42), self.root)
        lookup.assert_called_once_with("cdb")
        self.assertEqual(run.call_count, 2)
        self.assertEqual(run.call_args.args[0][:3], ["fixture-cdb", "-z", str(owned)])
        self.assert_quiet(run.call_args)

    def test_posix_calls_have_no_windows_options(self):
        for system, clipboard in (("darwin", "pbpaste"), ("linux", "xclip")):
            replies = [subprocess.CompletedProcess([], 0, '{"pid": 123}', ""),
                       subprocess.CompletedProcess([], 0, b"clipboard", b""),
                       subprocess.CompletedProcess([], 0, b'HTTP/2 200 OK\r\n\r\n{"status":"completed"}')]
            with self.subTest(system=system), patch("sys.platform", system), patch("subprocess.run", side_effect=replies) as run:
                self.assertEqual(console_kwargs(), {})
                self.assertEqual(logged_console_kwargs(), {})
                folder_dialog.run_picker(["osascript"], {}, self.root / "picker.log")
                self.assertEqual(host_clipboard._run([clipboard]), b"clipboard")
                self.assertEqual(GitHubArtifacts("fixture/example", "1").run_status(), "completed")
                for call in run.call_args_list:
                    self.assertNotIn("creationflags", call.kwargs)
                    self.assertNotIn("startupinfo", call.kwargs)

    def test_hosted_loader_includes_the_real_probe_only_with_windows_opt_in(self):
        import test_background_job
        with patch.dict("os.environ", QA_WINDOWS_CONSOLE_E2E="1"):
            suite = unittest.TestLoader().loadTestsFromModule(test_background_job)
        def ids(group):
            for item in group:
                if isinstance(item, unittest.TestSuite):
                    yield from ids(item)
                else:
                    yield item.id()
        selected = list(ids(suite))
        self.assertIn(self.id(), selected)
        self.assertEqual(sum(name.startswith("test_windows_console_visibility.") for name in selected), 1)
        with patch.dict("os.environ", QA_WINDOWS_CONSOLE_E2E="0"):
            ordinary = list(ids(unittest.TestLoader().loadTestsFromModule(test_background_job)))
        self.assertFalse(any(name.startswith("test_windows_console_visibility.") for name in ordinary))

    def test_compatible_creation_flags_are_preserved_and_conflicts_rejected(self):
        self.assertEqual(console_kwargs(creationflags=0x200), {"creationflags": NO_WINDOW | 0x200})
        for conflicting in (NEW_CONSOLE, DETACHED):
            with self.subTest(flag=conflicting), self.assertRaises(ValueError):
                console_kwargs(creationflags=conflicting | 0x200)
