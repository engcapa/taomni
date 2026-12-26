"""Regression tests for host_open_files_in_running_app native verb."""

from __future__ import annotations

import json
import os
import platform
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase

from qa_ui_auto.native_steps import NativeStepContext, run_native_step
from qa_ui_auto.steps import StepError


def _make_stub_executable(directory: Path, name: str, *, exit_code: int = 0, sleep_sec: float = 0.0) -> Path:
    if platform.system() == "Windows":
        script = directory / f"{name}.cmd"
        lines = ["@echo off"]
        if sleep_sec > 0:
            lines.append(f"ping -n {int(sleep_sec) + 2} 127.0.0.1 >nul")
        lines.append(f"echo %*")
        lines.append(f"exit /b {exit_code}")
        script.write_text("\r\n".join(lines) + "\r\n", encoding="utf-8")
        return script
    script = directory / name
    lines = ["#!/bin/sh"]
    if sleep_sec > 0:
        lines.append(f"sleep {sleep_sec}")
    lines.append('printf "%s\n" "$*"')
    lines.append(f"exit {exit_code}")
    script.write_text("\n".join(lines) + "\n", encoding="utf-8")
    os.chmod(script, 0o755)
    return script


class OpenFilesHandoffTest(TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.case = self.root / "report" / "case"
        self.case.mkdir(parents=True)
        self.file_a = self.case / "alpha.txt"
        self.file_a.write_text("alpha", encoding="utf-8")

    def _ctx(self, app: Path) -> NativeStepContext:
        return NativeStepContext(SimpleNamespace(application=app), self.case, {})

    def test_handoff_records_evidence_and_succeeds(self):
        app = _make_stub_executable(self.root, "stub_ok", exit_code=0)
        msg = run_native_step(
            self._ctx(app),
            "host_open_files_in_running_app",
            {"paths": [str(self.file_a)], "timeout_sec": 10},
        )
        self.assertIn("handed off 1 path(s)", msg)
        artifact = self.case / "native-open-files-handoff.json"
        records = json.loads(artifact.read_text(encoding="utf-8"))
        self.assertEqual(len(records), 1)
        self.assertEqual(records[0]["returncode"], 0)
        self.assertEqual(records[0]["paths"], [str(self.file_a.resolve())])

    def test_nonzero_exit_raises_step_error(self):
        app = _make_stub_executable(self.root, "stub_fail", exit_code=2)
        with self.assertRaisesRegex(StepError, "exited with 2"):
            run_native_step(
                self._ctx(app),
                "host_open_files_in_running_app",
                {"paths": [str(self.file_a)], "timeout_sec": 10},
            )

    def test_timeout_raises_step_error(self):
        app = _make_stub_executable(self.root, "stub_slow", exit_code=0, sleep_sec=5)
        with self.assertRaisesRegex(StepError, "did not hand off"):
            run_native_step(
                self._ctx(app),
                "host_open_files_in_running_app",
                {"paths": [str(self.file_a)], "timeout_sec": 0.5},
            )

    def test_rejects_paths_outside_report_root(self):
        app = _make_stub_executable(self.root, "stub_ok", exit_code=0)
        outside = self.root / "outside.txt"
        outside.write_text("nope", encoding="utf-8")
        with self.assertRaisesRegex(StepError, "inside report root"):
            run_native_step(
                self._ctx(app),
                "host_open_files_in_running_app",
                {"paths": [str(outside)]},
            )
