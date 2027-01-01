"""A native restart can make exactly one decision for the named synthetic report."""
import hashlib
import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

from qa_ui_auto.offline_report_exit import AUTHORITY, CASE_ID, DECISION, DISCARD, REQUIRED, ReportExit
from qa_ui_auto.steps import StepError


class OfflineReportExitTests(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve()
        directory = root / "platform-workspaces" / (CASE_ID + "-w0-test") / "file-open-aa"
        directory.mkdir(parents=True)
        self.file = directory / "report.html"
        self.file.write_bytes(b"<p>report</p>")
        self.session = SimpleNamespace(
            transport="tauri-driver", deadline=None, request=Mock(side_effect=self.request),
            execute=Mock(side_effect=self.execute), click=Mock(), endpoint=lambda path: path,
        )
        fixture = SimpleNamespace(case_id=CASE_ID, values={
            "file_open_root": str(directory), "file_open_html_sha": hashlib.sha256(self.file.read_bytes()).hexdigest(),
        })
        self.ctx = SimpleNamespace(case_dir=root / CASE_ID, fixture_context=fixture, session=self.session)
        self.current = "main"
        self.labels = {"main": "main", "child": "html-preview-" + "a" * 32, "overlay": "screenshot-overlay"}
        self.before = {**REQUIRED, "label": self.labels["child"], "id": "b" * 32, "dialogs": 0, "modalCount": 0}
        self.review = {**self.before, **DECISION}
        self.results = [self.before, self.review, True]
        windows = patch("qa_ui_auto.offline_report_exit.platform.system", return_value="Windows")
        windows.start()
        self.addCleanup(windows.stop)

    def execute(self, script):
        return self.labels[self.current]

    def request(self, method, path, data=None):
        if method == "GET" and path == "/window":
            return self.current
        if method == "GET" and path == "/window/handles":
            return list(self.labels)
        if method == "POST" and path == "/window":
            self.current = data["handle"]
            return None
        self.assertEqual((method, path), ("POST", "/execute/sync"))
        self.assertEqual(data["args"][0], self.file.as_posix())
        return self.results.pop(0)

    def test_fixed_lifecycle_denials_preserve_only_safe_outcomes(self):
        self.ctx.case_dir.mkdir()
        for location, owner, reason in [("main", "main", "browser-exit-stale"),
                                        ("detached", "child", "application-control-denied")]:
            before = {**self.before, "label": self.labels[owner]}
            refused = {"exit_app": reason, "restart_app": reason, "plugin_mfa_migrate_and_restart": reason,
                       "updater_install_on_exit": "update-resource-unavailable" if location == "main" else reason,
                       "sameDraft": True, "sameOwner": True}
            self.session.request.side_effect = [before, {**refused, "secret": "ignored"}, before]
            ReportExit(self.ctx, location).check_authority(self.session)
            self.assertEqual(self.session.request.call_args_list[-2].args, ("POST", "/execute/async", {
                "script": AUTHORITY, "args": [before["label"], before["id"], False],
            }))
            receipt = self.ctx.case_dir / f"lifecycle-authority-{location}.json"
            self.assertEqual(json.loads(receipt.read_text()), {**refused, "location": location, "sameSource": True})
        self.session.click.assert_not_called()

    def test_bare_linux_root_is_an_exact_match_and_still_requires_all_denials(self):
        # Exercise the actual preflight in a local document model. Do not
        # invoke a real app or make any call from an unrecognized window.
        script = r"""
const probe = new Function(JSON.parse(process.argv[1]));
const calls = [];
globalThis.window = globalThis.top = {
  __TAURI_INTERNALS__: {
    metadata: {currentWindow: {label: 'main'}},
    async invoke(command) {
      calls.push(command);
      throw command === 'updater_install_on_exit' ? 'update-resource-unavailable' : 'browser-exit-stale';
    },
  },
};
globalThis.localStorage = {getItem() { return 'stable-draft'; }};
globalThis.document = {querySelector() { return {dataset: {tabId: 'report'}}; }};
async function check(href, linux, label='main', tab='report') {
  calls.length = 0;
  globalThis.location = {href};
  window.__TAURI_INTERNALS__.metadata.currentWindow.label = label;
  const result = await new Promise(resolve => probe('main', tab, linux, resolve));
  return [result?.sameDraft === true && result?.sameOwner === true, [...calls]];
}
(async () => {
  const results = [];
  for (const url of ['tauri://localhost/', 'https://tauri.localhost/', 'tauri://localhost']) {
    results.push(await check(url, true));
  }
  results.push(await check('tauri://localhost', false));
  results.push(await check('tauri://localhost', true, 'other'));
  results.push(await check('tauri://localhost', true, 'main', 'different-tab'));
  for (const url of ['tauri://localhost:5001', 'tauri://localhost.example/', 'https://example.test/']) {
    results.push(await check(url, true));
  }
  console.log(JSON.stringify(results));
})();
"""
        result = subprocess.run(["node", "-e", script, json.dumps(AUTHORITY)], timeout=10,
                                capture_output=True, text=True, check=True)
        commands = ["exit_app", "restart_app", "plugin_mfa_migrate_and_restart", "updater_install_on_exit"]
        self.assertEqual(json.loads(result.stdout), [[True, commands]] * 3 + [[False, []]] * 6)

    def test_wrong_owner_changed_draft_and_wrong_error_never_pass(self):
        self.ctx.case_dir.mkdir()
        denied = {"exit_app": "application-control-denied", "restart_app": "application-control-denied",
                  "plugin_mfa_migrate_and_restart": "application-control-denied",
                  "updater_install_on_exit": "application-control-denied", "sameDraft": True, "sameOwner": True}
        for calls in [[{**self.before, "label": "main"}], [self.before, None],
                      [self.before, {**denied, "sameDraft": 1}], [self.before, {**denied, "sameOwner": False}],
                      [self.before, {**denied, "restart_app": "browser-exit-stale"}],
                      [self.before, {**denied, "updater_install_on_exit": "update-resource-unavailable"}],
                      [self.before, denied, {**self.before, "id": "0" * 32}]]:
            self.session.request.side_effect = calls
            with self.assertRaises(StepError):
                ReportExit(self.ctx, "detached").check_authority(self.session)
        self.assertFalse(list(self.ctx.case_dir.iterdir()))
        self.session.click.assert_not_called()

    def test_exact_child_decision_once_then_restore_main_for_application_confirmation(self):
        report = ReportExit(self.ctx, "detached")
        report.prepare(self.session)
        self.assertEqual(self.current, "main")
        self.session.click.side_effect = lambda _: self.assertEqual(self.current, "child")
        report.decide(self.session, 1)
        self.assertEqual(self.current, "main")
        report.verify_pending(self.session)
        self.assertTrue(report.record["retainedBeforeConfirmation"])
        with self.assertRaisesRegex(StepError, "will not repeat"):
            report.decide(self.session, 1)
        self.session.click.assert_called_once_with(DISCARD)

    def test_unrelated_cases_and_files_are_never_eligible(self):
        self.ctx.fixture_context.case_id = "another"
        with self.assertRaises(StepError):
            ReportExit(self.ctx, "main")
        self.ctx.fixture_context.case_id = CASE_ID
        for name in ["other", True, None]:
            with self.assertRaises(StepError):
                ReportExit(self.ctx, name)
        self.file.write_bytes(b"replacement")
        with self.assertRaises(StepError):
            ReportExit(self.ctx, "main")
        self.session.click.assert_not_called()

    def test_a_preexisting_prompt_or_multiple_windows_fail_before_any_action(self):
        for change in [{"draft": False}, {"dirty": False}, {"dialogs": 1}, {"modalCount": 1}, {"id": ""}]:
            self.results = [{**self.before, **change}]
            with self.assertRaises(StepError):
                ReportExit(self.ctx, "detached").prepare(self.session)
        self.labels["another"] = "html-preview-" + "b" * 32
        with self.assertRaises(StepError):
            ReportExit(self.ctx, "detached").prepare(self.session)
        self.assertEqual(self.current, "main")
        self.session.click.assert_not_called()

    def test_replacements_wrong_actions_and_source_changes_do_not_dispatch(self):
        for change in [{"intent": "close"}, {"id": "c" * 32}, {"label": "main"}, {"samePath": False},
                       {"total": "2"}, {"tabs": 2}, {"enabled": False}, {"visible": False}, {"safeFocus": False},
                       {"buttonCount": 2}, {"modalCount": 2}, {"discard": "Delete"}, {"draft": False}]:
            self.results = [self.before, {**self.review, **change}]
            report = ReportExit(self.ctx, "detached")
            report.prepare(self.session)
            with self.subTest(change=change), self.assertRaises(StepError):
                report.decide(self.session, 1)
        self.results = [self.before, self.review]
        report = ReportExit(self.ctx, "detached")
        report.prepare(self.session)
        self.file.write_bytes(b"changed during review")
        with self.assertRaises(StepError):
            report.decide(self.session, 1)
        self.session.click.assert_not_called()

    def test_an_uncertain_click_is_not_replayed_and_a_lost_draft_vetoes_final_confirmation(self):
        report = ReportExit(self.ctx, "detached")
        report.prepare(self.session)
        self.session.click.side_effect = RuntimeError("connection lost")
        with self.assertRaisesRegex(RuntimeError, "connection lost"):
            report.decide(self.session, 1)
        with self.assertRaises(StepError):
            report.decide(self.session, 1)
        self.session.click.assert_called_once()
        self.assertEqual(self.current, "main")
        self.results = [{**self.before, "label": "main"}, {**self.review, "label": "main"}, False]
        self.session.click.side_effect = None
        main = ReportExit(self.ctx, "main")
        main.prepare(self.session)
        main.decide(self.session, 1)
        with self.assertRaisesRegex(StepError, "draft lost"):
            main.verify_pending(self.session)
