"""Real Windows foreground regression. Local opt-in never replaces the clipboard."""
from __future__ import annotations

from contextlib import ExitStack, contextmanager
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import unittest
from unittest.mock import patch
import zipfile

if sys.platform != "win32":
    raise unittest.SkipTest("Windows desktop required")


FOREGROUND = 0x0003  # EVENT_SYSTEM_FOREGROUND
SHOW = 0x8002  # EVENT_OBJECT_SHOW
GA_ROOT = 2
CONSOLE_CLASSES = {"ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"}


def local_probe():
    return os.getenv("QA_WINDOWS_CONSOLE_LOCAL") == "1" and not os.getenv("GITHUB_ACTIONS")


def require_desktop():
    if local_probe():
        return
    if (os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.getenv("QA_WINDOWS_CONSOLE_E2E") != "1"):
        raise RuntimeError("The console probe requires an explicitly selected Windows QA desktop")


def process_session(pid: int) -> int:
    session = wt.DWORD()
    api = ct.WinDLL("kernel32", use_last_error=True)
    if not api.ProcessIdToSessionId(pid, ct.byref(session)):
        raise ct.WinError(ct.get_last_error())
    return session.value


class ObservedProcess(subprocess.Popen):
    """Record the test worker's immediate children without logging command lines."""

    def __init__(self, args, *rest, **kwargs):
        super().__init__(args, *rest, **kwargs)
        print(json.dumps(dict(time=time.monotonic(), stage="spawn", parent=os.getpid(),
                              pid=self.pid, tool=Path(args[0]).name)), flush=True)


def exercise(mode: str, directory: Path) -> None:
    """Run real helpers in a parent with the requested console attachment."""
    require_desktop()
    import background_job
    from ci_live_shards import GitHubArtifacts
    from qa_ui_auto import folder_dialog, host_clipboard
    from test_background_job import state_for

    kernel = ct.WinDLL("kernel32", use_last_error=True)
    attached = kernel.GetConsoleProcessList((wt.DWORD * 1)(), 1) > 0
    if attached != (mode == "attached"):
        raise RuntimeError("Incorrect test parent console attachment")

    def stage(name, **details):
        print(json.dumps(dict(time=time.monotonic(), mode=mode, stage=name, **details)), flush=True)

    stage("ready", pid=os.getpid(), parent=os.getppid(), attached=attached)
    if sys.stdin.readline().strip() != "start":
        raise RuntimeError("Missing foreground observer handshake")
    stage("clipboard")
    if local_probe():
        # Exercise PowerShell -STA without reading or changing personal content.
        host_clipboard.targets()
    else:
        text = "QA console 中文\r\n"
        try:
            host_clipboard.set_text(text)
            if host_clipboard.get_text() != text:
                raise RuntimeError("Clipboard round trip failed")
        finally:
            host_clipboard.clear()

    stage("pwsh")
    picker = folder_dialog.run_picker(
        ["pwsh.exe", "-NoProfile", "-NonInteractive", "-Command", "[Console]::Write('ok')"],
        dict(os.environ), directory / "picker.log")
    if picker.returncode or picker.stdout != "ok":
        raise RuntimeError("PowerShell 7 helper did not complete")

    stage("cli")
    from ci_services import command
    from qa_ui_auto.console_process import logged_console_kwargs
    if command(["cmd.exe", "/d", "/c", "echo qa-service"]) != "qa-service":
        raise RuntimeError("Service helper lost its output")
    subprocess.run([sys.executable, "-c", "import sys; print('qa-stdout'); print('qa-stderr', file=sys.stderr)"],
                   check=True, **logged_console_kwargs())

    stage("monitor")
    # Exercise the actual subprocess options, but use an offline console
    # executable instead of contacting GitHub or using the runner's account.
    archive = directory / "fixture.zip"
    with zipfile.ZipFile(archive, "w") as output:
        output.writestr("marker", b"received")
    real_run = subprocess.run

    def offline_gh(argv, **options):
        if argv[:2] != ["gh", "api"]:
            raise AssertionError("unexpected monitor command")
        if argv[-1].endswith("/zip"):
            payload = archive.read_bytes()
        else:
            payload = b'HTTP/2 200 OK\r\n\r\n{"status":"completed"}'
        return real_run([sys.executable, "-c", f"import sys; sys.stdout.buffer.write({payload!r})"], **options)

    with patch("ci_live_shards.subprocess.run", side_effect=offline_gh):
        client = GitHubArtifacts("fixture/example", "1")
        for _ in range(2):
            if client.run_status() != "completed":
                raise RuntimeError("Monitor returned the wrong status")
        client.download({"id": 42}, directory / "report")
    if (directory / "report/marker").read_bytes() != b"received":
        raise RuntimeError("Monitor lost the archive contents")

    stage("short")
    log = directory / "background job.log"
    state = state_for(log)
    start = ["start", "--name", "console", "--log", str(log), "--cwd", str(directory),
             "--no-env-inherit", "--", sys.executable, "-u", "-c"]
    background_job.main([*start, "raise SystemExit(3)"])
    stage("short-started", wrapper=json.loads(state.read_text(encoding="utf-8"))["pid"])
    if background_job.main(["wait", "--state", str(state), "--timeout", "20", "--poll", "0.1"]) != 3:
        raise RuntimeError("Short task exit code lost")

    stage("restart")
    background_job.main([*start, "import os,time; print(os.getpid(),flush=True); time.sleep(45)"])
    try:
        job = json.loads(state.read_text(encoding="utf-8"))
        wrapper = job["pid"]
        if not job["log_start"] or background_job._read_exit_code(log, job["log_start"]) is not None:
            raise RuntimeError("Restart reused a prior exit marker")
        end = time.monotonic() + 15
        while time.monotonic() < end:
            output = log.read_bytes()[job["log_start"]:]
            if output.endswith(b"\n"):
                break
            time.sleep(.05)
        else:
            raise RuntimeError("Resident task did not publish its PID")
        child = int(output.strip())
        sessions = [process_session(pid) for pid in (os.getpid(), wrapper, child)]
        stage("resident", wrapper=wrapper, child=child, sessions=sessions)
        if not sessions[0] or len(set(sessions)) != 1:
            raise RuntimeError("WMI launched outside the observed interactive desktop session")
        if not all(background_job._pid_alive(pid) for pid in (wrapper, child)):
            raise RuntimeError("Resident task failed to start")
        background_job.main(["status", "--state", str(state), "--tail", "1"])
    finally:
        stage("stop")
        if background_job.main(["stop", "--state", str(state)]):
            raise RuntimeError("Resident wrapper survived stop")
    if background_job._pid_alive(child):
        raise RuntimeError("Resident command survived stop")
    stage("done")


@contextmanager
def observe_windows(user, events):
    """The Tk thread owns both out-of-context hooks and pumps their messages."""
    callback = ct.WINFUNCTYPE(None, wt.HANDLE, wt.DWORD, wt.HWND, wt.LONG, wt.LONG, wt.DWORD, wt.DWORD)
    user.SetWinEventHook.argtypes = [wt.DWORD, wt.DWORD, wt.HMODULE, callback, wt.DWORD, wt.DWORD, wt.DWORD]
    user.SetWinEventHook.restype = wt.HANDLE
    user.UnhookWinEvent.argtypes = [wt.HANDLE]
    user.GetAncestor.argtypes = [wt.HWND, wt.UINT]
    user.GetAncestor.restype = wt.HWND

    @callback
    def record(_hook, event, hwnd, obj, child, _thread, _tick):
        if not hwnd or (event == SHOW and (obj or child)):
            return
        if event == SHOW and user.GetAncestor(hwnd, GA_ROOT) not in (None, hwnd):
            return
        pid = wt.DWORD()
        user.GetWindowThreadProcessId(hwnd, ct.byref(pid))
        name = ct.create_unicode_buffer(256)
        user.GetClassNameW(hwnd, name, len(name))
        events.append(dict(time=time.monotonic(), event=event, hwnd=hwnd, pid=pid.value,
                           window_class=name.value, visible=bool(user.IsWindowVisible(hwnd))))

    with ExitStack() as hooks:
        for event in (SHOW, FOREGROUND):
            hook = user.SetWinEventHook(event, event, None, record, 0, 0, 0)  # WINEVENT_OUTOFCONTEXT
            if not hook:
                raise ct.WinError(ct.get_last_error())
            hooks.callback(user.UnhookWinEvent, hook)
        yield


def visible_consoles(user):
    handles = set()

    @ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def collect(hwnd, _):
        if user.IsWindowVisible(hwnd):
            name = ct.create_unicode_buffer(256)
            user.GetClassNameW(hwnd, name, len(name))
            if name.value in CONSOLE_CLASSES:
                handles.add(hwnd)
        return True

    if not user.EnumWindows(collect, 0):
        raise ct.WinError(ct.get_last_error())
    return handles


@unittest.skipUnless(os.environ.get("QA_WINDOWS_CONSOLE_E2E") == "1" or local_probe(), "Windows console opt-in")
class ConsoleVisibilityTests(unittest.TestCase):
    def test_helpers_do_not_show_consoles_or_interrupt_foreground(self):
        require_desktop()
        from ci_desktop import Desktop
        from test_background_job import cleanup_directory

        report = (Path("qa-ui-auto-report/_local") / f"console-{os.getpid()}-{time.time_ns()}"
                  if local_probe() else Path("qa-contract-output/console"))
        print(f"Console evidence: {report}", flush=True)
        with Desktop(report, ["display"]) as desktop:
            for mode in ("attached", "detached"):
                with self.subTest(mode=mode), cleanup_directory() as directory:
                    evidence = {"session": desktop.facts["session_id"], "events": [], "passed": False,
                                "mode": mode, "observer": os.getpid(), "local": local_probe()}
                    try:
                        self.measure(mode, directory, evidence)
                        evidence["passed"] = True
                    finally:
                        (report / f"{mode}.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")

    def measure(self, mode, directory, evidence):
        import tkinter as tk
        from qa_ui_auto.browser_windows_input import _activate, window_api

        user = window_api()
        kernel = ct.WinDLL("kernel32", use_last_error=True)
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        flags = subprocess.CREATE_NEW_CONSOLE if mode == "attached" else subprocess.DETACHED_PROCESS
        command = [sys.executable, str(Path(__file__).resolve()), mode, str(directory)]
        trace = directory / "trace.txt"
        with trace.open("wb") as output, subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
            startupinfo=startup, creationflags=flags,
        ) as worker:
            try:
                end = time.monotonic() + 20
                while b'"ready"' not in trace.read_bytes():
                    if worker.poll() is not None or time.monotonic() >= end:
                        self.fail("Windows console probe did not become ready")
                    time.sleep(.05)
                root = tk.Tk()
                root.title("Taomni QA")
                root.geometry("210x60+80+80")
                try:
                    # First activate our own window. The second window then gives
                    # both hooks a distinct activation to observe before the run.
                    root.update()
                    anchor = user.GetAncestor(root.winfo_id(), GA_ROOT)
                    self.assertTrue(anchor)
                    _activate(user, anchor, kernel.GetCurrentThreadId())
                    target = tk.Toplevel(root)
                    target.withdraw()
                    target.title("QA console foreground reference")
                    target.geometry("240x70+80+80")
                    target.update_idletasks()
                    events = evidence["events"]
                    with observe_windows(user, events):
                        target.deiconify()
                        root.update()
                        reference = user.GetAncestor(target.winfo_id(), GA_ROOT)
                        self.assertTrue(reference)
                        _activate(user, reference, kernel.GetCurrentThreadId())
                        end = time.monotonic() + 3
                        while time.monotonic() < end:
                            root.update()
                            if {row["event"] for row in events if row["hwnd"] == reference} == {SHOW, FOREGROUND}:
                                break
                            time.sleep(.01)
                        else:
                            self.fail("Both hooks must observe the visible reference window before testing")
                        self.assertEqual(user.GetForegroundWindow(), reference)
                        evidence.update(reference=reference, control_events=len(events))
                        baseline = visible_consoles(user)
                        evidence["baseline_consoles"] = sorted(baseline)
                        assert worker.stdin is not None
                        worker.stdin.write(b"start\n")
                        worker.stdin.flush()
                        deadline = time.monotonic() + 90
                        lost_focus = False
                        new_consoles = set()
                        while worker.poll() is None:
                            root.update()
                            lost_focus |= user.GetForegroundWindow() != reference
                            new_consoles.update(visible_consoles(user) - baseline)
                            if time.monotonic() > deadline:
                                self.fail("Windows console probe timed out")
                            time.sleep(.02)
                        root.update()
                        evidence.update(lost_focus=lost_focus, new_consoles=sorted(new_consoles))
                        self.assertEqual(worker.returncode, 0)
                        self.assertFalse(lost_focus or new_consoles)
                        self.assertEqual(user.GetForegroundWindow(), reference)
                        for row in events[evidence["control_events"]:]:
                            if row["event"] == FOREGROUND:
                                self.assertEqual(row["hwnd"], reference, row)
                            else:
                                self.assertTrue(row["window_class"], f"Unresolved window event: {row}")
                                self.assertNotIn(row["window_class"], CONSOLE_CLASSES, row)
                finally:
                    root.destroy()
            finally:
                if worker.poll() is None:
                    worker.kill()
                    worker.wait(timeout=10)
                # Keep only the controlled phase/PID data, not the wrapper,
                # environment, clipboard, or commands printed by the launcher.
                lines = trace.read_text(encoding="utf-8").splitlines()
                evidence["stages"] = [json.loads(line) for line in lines if line.startswith('{"time":')]
        self.assertIn("qa-stdout", lines)
        self.assertIn("qa-stderr", lines)
        self.assertEqual(evidence["stages"][-1]["stage"], "done")


if __name__ == "__main__":
    with patch.object(subprocess, "Popen", ObservedProcess):
        exercise(sys.argv[1], Path(sys.argv[2]))
