from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto import browser_tracing


class BrowserTracingTests(unittest.TestCase):
    def test_file_frame_probe_keeps_action_trace_without_snapshot_or_screencast(self):
        context = Mock()
        report = browser_tracing.start(context, {"steps": [
            {"open": "http://fixture"}, {"measure_workspace_file_open": {"label": "cold"}},
        ]})
        context.tracing.start.assert_called_once_with(screenshots=False, snapshots=False, sources=False)
        self.assertEqual(report, {"screenshots": False, "snapshots": False, "sources": False, "started": True})

    def test_other_cases_retain_full_trace_recording(self):
        for steps in [[], [{"click": "button"}], [{"measure_terminal_input": {}}]]:
            with self.subTest(steps=steps):
                context = Mock()
                browser_tracing.start(context, {"tags": ["performance"], "steps": steps})
                context.tracing.start.assert_called_once_with(screenshots=True, snapshots=True, sources=False)

    def test_trace_start_failure_is_explicit(self):
        context = Mock()
        context.tracing.start.side_effect = RuntimeError("recorder unavailable")
        report = browser_tracing.start(context, {"steps": []})
        self.assertFalse(report["started"])
        self.assertIn("recorder unavailable", report["error"])

    def test_failure_keeps_trace_and_existing_screenshot_html(self):
        context = Mock()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            case = root / "case"
            failure = {"message": "slow frame", "artifacts": {"screenshot": "case/failure.png", "html": "case/failure.html"}}
            browser_tracing.stop(context, case, root, failure)
            context.tracing.stop.assert_called_once_with(path=str(case / "trace.zip"))
        self.assertEqual(failure["message"], "slow frame")
        self.assertEqual(failure["artifacts"], {"screenshot": "case/failure.png", "html": "case/failure.html", "trace": "case/trace.zip"})

    def test_passing_case_discards_trace(self):
        context = Mock()
        browser_tracing.stop(context, Path("report/case"), Path("report"), None)
        context.tracing.stop.assert_called_once_with()

    def test_stop_failure_preserves_original_failure_and_does_not_invent_trace(self):
        context = Mock()
        context.tracing.stop.side_effect = RuntimeError("closed browser")
        failure = {"message": "slow frame", "artifacts": {"screenshot": "failure.png"}}
        browser_tracing.stop(context, Path("report/case"), Path("report"), failure)
        self.assertEqual(failure, {"message": "slow frame", "artifacts": {"screenshot": "failure.png"}})


class BrowserCleanupTests(unittest.TestCase):
    def finish(self, *, windows=True, failed=True, page_error=False, trace_error=False):
        events = []
        context, evidence = Mock(), Mock()
        first, popup = Mock(), Mock()
        context.pages = [first, popup]
        failure = {"message": "original", "artifacts": {"html": "case/error.html"}} if failed else None
        record = {"started": True}
        evidence.close.side_effect = lambda: events.append("evidence")

        def close_first(*, run_before_unload):
            self.assertFalse(run_before_unload)
            events.append("first")
            context.pages.remove(first)
            if page_error:
                raise RuntimeError("page already closed")

        def export(**kwargs):
            self.assertEqual(kwargs, {"path": str(Path("root/case/trace.zip"))} if failed else {})
            events.append("trace")
            if trace_error:
                raise RuntimeError("trace export failed")

        first.close.side_effect = close_first
        popup.close.side_effect = lambda run_before_unload: events.append("popup")
        context.tracing.stop.side_effect = export
        context.close.side_effect = lambda: events.append("context")
        with patch.object(browser_tracing.sys, "platform", "win32" if windows else "linux"):
            browser_tracing.finish(context, evidence, Path("root/case"), Path("root"), failure, record)
        self.assertEqual(set(record["cleanup"]["seconds"]), {"listeners", "pages", "trace", "context"})
        self.assertTrue(all(t >= 0 for t in record["cleanup"]["seconds"].values()))
        self.assertGreater(record["cleanup"]["process_id"], 0)
        return events, failure, record

    def test_windows_releases_pages_after_captures_and_before_exporting_the_entire_trace(self):
        events, failure, record = self.finish()
        self.assertEqual(events, ["evidence", "first", "popup", "trace", "context"])
        self.assertEqual(record["cleanup"]["pages_closed"], 2)
        self.assertEqual(failure["message"], "original")
        self.assertEqual(failure["artifacts"]["html"], "case/error.html")
        self.assertEqual(failure["artifacts"]["trace"], str(Path("case/trace.zip")))

    def test_other_platforms_and_successful_cases_retain_context_owned_teardown(self):
        for kwargs in (dict(windows=False), dict(failed=False)):
            events, _, record = self.finish(**kwargs)
            self.assertEqual(events, ["evidence", "trace", "context"])
            self.assertEqual(record["cleanup"]["pages_closed"], 0)

    def test_closed_page_does_not_prevent_other_pages_or_the_failure_trace(self):
        events, failure, record = self.finish(page_error=True)
        self.assertEqual(events, ["evidence", "first", "popup", "trace", "context"])
        self.assertEqual(record["cleanup"]["pages_closed"], 1)
        self.assertEqual(record["cleanup"]["page_errors"], ["RuntimeError"])
        self.assertIn("trace", failure["artifacts"])

    def test_trace_error_is_visible_and_never_erases_original_diagnostics(self):
        events, failure, record = self.finish(trace_error=True)
        self.assertEqual(events[-2:], ["trace", "context"])
        self.assertEqual(failure, {"message": "original", "artifacts": {"html": "case/error.html"}})
        self.assertEqual(record["cleanup"]["trace_error"], "RuntimeError")


if __name__ == "__main__":
    unittest.main()
