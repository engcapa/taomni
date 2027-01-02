"""Windows comparison receipts and foreground diagnostic-owner regressions."""
from __future__ import annotations

import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import uuid

from qa_ui_auto.fixtures.browser_compat import native_consent as native
from qa_ui_auto.fixtures.browser_compat import windows_admission as admission
from qa_ui_auto.fixtures.browser_compat import windows_consent as consent
from qa_ui_auto.steps import StepError


def ok():
    return dict(schema=1, stage="sockets", diagnostic=False, admitted=True, elapsedMs=6035,
                childMask=7, line=0, win32=None, wfp=0, timeout=False)


class AdmissionTests(unittest.TestCase):
    def test_rejects_unknown_fields_free_text_invalid_stages_and_bounds(self):
        self.assertEqual(admission.project(json.dumps(ok())), ok())
        failure = dict(ok(), admitted=False, stage="wfp-rules", wfp=0x80320011)
        self.assertEqual(admission.project(json.dumps(failure)), failure)
        for key, value in (("url", "private"), ("stage", "secret"), ("schema", True), ("elapsedMs", -1),
                           ("diagnostic", 1), ("wfp", -1), ("line", 2**32), ("childMask", 64),
                           ("stage", []), ("timeout", True), ("win32", 5)):
            with self.subTest(key=key), self.assertRaises(StepError):
                admission.project(json.dumps(dict(ok(), **{key: value})))

    def test_collection_does_not_follow_an_alias_or_open_in_progress_records(self):
        with TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            self.assertEqual(admission.collect(home), [])
            folder = home / "data/.qa-browser-metrics"
            folder.mkdir(parents=True)
            path = folder / f"{uuid.uuid4()}.json"
            path.write_text(json.dumps(ok()), encoding="utf-8")
            (folder / ".tmpRBr0j4").write_text("{", encoding="utf-8")
            self.assertEqual(admission.collect(home), [ok()])
            (folder / f"{uuid.uuid4()}.json").hardlink_to(path)
            with self.assertRaises(StepError):
                admission.collect(home)

    def test_watch_accepts_only_bounded_failure_codes_and_never_replaces_admission(self):
        row = dict(schema=1, stage="child-command", line=419, kind="refused")
        self.assertEqual(admission.project_watch(json.dumps(row)), row)
        for key, value in (("schema", True), ("schema", 2), ("url", "secret"), ("kind", "path"),
                           ("line", False), ("line", -1), ("line", 2**32), ("kind", []),
                           ("stage", "private"), ("stage", "entry"), ("stage", {})):
            with self.subTest(key=key), self.assertRaises(StepError):
                admission.project_watch(json.dumps(dict(row, **{key: value})))
        with self.assertRaises(StepError):
            admission.project_watch(json.dumps(ok()))
        with self.assertRaises(StepError):
            admission.project(json.dumps(row))
        with TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            metrics = home / "data/.qa-browser-metrics"
            metrics.mkdir(parents=True)
            (metrics / f"{uuid.uuid4()}.json").write_text(json.dumps(ok()), encoding="utf-8")
            self.assertEqual(admission.watch_failures(home), [])
            folder = home / "data/.qa-browser-watch"
            folder.mkdir()
            path = folder / f"{uuid.uuid4()}.json"
            path.write_text(json.dumps(row), encoding="utf-8")
            (folder / ".tmpRBr0j4").write_text("{", encoding="utf-8")
            self.assertEqual(admission.collect(home), [ok()])
            self.assertEqual(admission.watch_failures(home), [row])
            (folder / f"{uuid.uuid4()}.json").hardlink_to(path)
            with self.assertRaises(StepError):
                admission.watch_failures(home)


class OwnershipTests(unittest.TestCase):
    def setUp(self):
        session = "plugin-" + str(uuid.uuid4())
        self.detached = dict(hash="#plugin=" + session, label="plugin-" + session,
                             main=False, detached=True, title="Tao Browser")
        self.main = dict(hash="", label="main", main=True, detached=False, title="Taomni")

    def test_core_pair_must_have_separate_webview_labels_and_exact_native_titles(self):
        self.assertEqual(consent.title(self.detached), "Tao Browser")
        self.assertEqual(consent.title(self.main), "Taomni")
        for invalid in (dict(self.detached, title="Taomni"), dict(self.detached, main=True),
                        dict(self.detached, label="main"), dict(self.detached, hash="#plugin=plugin-stale"),
                        dict(self.main, label=self.detached["label"]), dict(self.main, hash=self.detached["hash"])):
            with self.assertRaises(StepError):
                consent.title(invalid)

    def test_verified_detached_owner_never_exempts_a_question_or_unrelated_window(self):
        ctx = Mock()
        ctx.session.execute.return_value = self.main
        case = Mock()
        case.lab.rows = []
        case.input.select.return_value = native.Window(1, 77, "Taomni")
        case.detached = 2
        gui = Mock()
        gui.GetClassName.return_value = "Tauri"
        with patch.dict(sys.modules, win32gui=gui), patch.object(native, "authorized"), \
                patch.object(native, "discover", return_value=[SimpleNamespace(pid=77)]), \
                patch.object(native, "SYSTEM_NAME", "Windows"), patch.object(native, "runtime_roots"):
            case.input.port.windows.return_value = [(1, 77, "Taomni"), (2, 77, "Tao Browser")]
            self.assertEqual(native.bind(case, ctx)["openQuestions"], 0)
            for row in [(3, 77, "Tao Browser"), (2, 78, "Tao Browser"), (2, 77, native.TITLE)]:
                case.input.port.windows.return_value = [row]
                with self.assertRaises(StepError):
                    native.bind(case, ctx)
            case.input.port.windows.return_value = [(2, 77, "Tao Browser")]
            gui.GetClassName.side_effect = ["Tauri", "#32770"]
            with self.assertRaises(StepError):
                native.bind(case, ctx)


class DialogTests(unittest.TestCase):
    bounds = (100, 50, 600, 450)

    def controls(self, *, final=False, route="Direct"):
        def item(text, x, key=""):
            return dict(kind="ControlType.Button" if key else "ControlType.Text", text=text, pid=42,
                        enabled=True, id=key, x=x, y=450 if key else 105)
        text = consent.WARNING if final else "Identity  Default\n" + consent.NORMAL
        result = [item("Confirm unsandboxed diagnostics" if final else "Start Tao Browser", 250),
                  item(text + "\n\nWeb route  " + route + "\n" + consent.ROUTE, 250),
                  item("Cancel", 155, "2")]
        if not final:
            result.append(item("Start with sandbox", 270, "101"))
        result.append(item("Disable sandbox for this session" if final else "Start unsandboxed diagnostics", 475, "102"))
        return result

    def test_each_decision_uses_exact_visible_question_and_correct_client_coordinates(self):
        for action in native.ACTIONS:
            final = action in consent.FINAL
            expected = {"ordinary": 170, "choose-off": 375, "confirm-off": 375}.get(action, 55)
            rows = self.controls(final=final)
            self.assertEqual(consent.point(rows, 42, self.bounds, action, False), (expected, 400))
        rows = self.controls(route="Fixed proxy")
        self.assertEqual(consent.point(rows, 42, self.bounds, "ordinary", True), (170, 400))
        with self.assertRaises(StepError):
            consent.point(rows, 42, self.bounds, "ordinary", False)

    def test_untrusted_or_unseen_controls_and_missing_warnings_cannot_authorize(self):
        rows = self.controls(final=True)
        for bad in (rows[:-1], rows + rows[-1:], rows[:1] + rows[2:], rows[1:],
                    [rows[0], dict(rows[1], text=rows[1]["text"].replace("exploit", "")), *rows[2:]],
                    *[rows[:-1] + [dict(rows[-1], **change)] for change in (
                        dict(id="101"), dict(pid=43), dict(x=0), dict(enabled=False), dict(text="OK"))]):
            with self.assertRaises(StepError):
                consent.point(bad, 42, self.bounds, "confirm-off", False)
