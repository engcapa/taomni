"""Playwright APIs accept their own page and frame types under a case deadline."""
from pathlib import Path
import json
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from qa_ui_auto.deadline import BudgetedPage, CaseTimeout, Deadline
from qa_ui_auto.file_open_profile import capture
from qa_ui_auto.steps.keyboard import step_compose_text


class Handle(SimpleNamespace):
    _impl_obj = object()


class BudgetedCdpTests(unittest.TestCase):
    def setUp(self):
        self.deadline = Deadline(30)
        self.session = Handle(send=Mock(), detach=Mock())
        self.page = Handle(
            context=Handle(browser=Handle(browser_type=Handle(name="chromium"))),
            keyboard=Handle(press=Mock()), locator=Mock(return_value=Handle(first=Handle(focus=Mock()))),
        )
        self.calls = []

        def create(page):
            self.calls.append(page)
            if page is not self.page:
                raise TypeError("expected Page or Frame")
            return self.session

        self.page.context.new_cdp_session = create
        self.subject = BudgetedPage(self.page, self.deadline)

    def test_composition_uses_the_current_page_and_one_session(self):
        ctx = SimpleNamespace(page=self.subject, dry_run=False)
        args = dict(selector="textarea", text="文", during_key="Enter")
        step_compose_text(ctx, args)
        self.assertEqual(len(self.calls), 1)
        self.assertIs(self.calls[0], self.page)
        self.page.locator.return_value.first.focus.assert_called_once()
        self.page.keyboard.press.assert_called_once_with("Enter")
        self.assertEqual([call.args[0] for call in self.session.send.call_args_list],
                         ["Input.imeSetComposition", "Input.insertText"])
        self.session.detach.assert_called_once()

    def test_file_open_profiler_retains_sample_and_detaches_on_action_failure(self):
        self.session.send.return_value = {"profile": {"samples": [3]}}
        with TemporaryDirectory() as folder:
            path = Path(folder) / "profile.json"
            with self.assertRaisesRegex(RuntimeError, "file did not open"):
                with capture(self.subject, path):
                    raise RuntimeError("file did not open")
            report = json.loads(path.read_bytes())
        self.assertTrue(report["available"])
        self.assertEqual(report["profile"], {"samples": [3]})
        self.session.detach.assert_called_once()

    def test_session_calls_cannot_escape_the_original_case_budget(self):
        session = self.subject.context.new_cdp_session(page=self.subject)
        self.deadline.expires = 0
        with self.assertRaises(CaseTimeout):
            session.send("Profiler.enable")
        self.session.send.assert_not_called()

    def test_rejects_an_unrelated_live_case_before_opening_a_session(self):
        with self.assertRaisesRegex(ValueError, "another case"):
            self.subject.context.new_cdp_session(BudgetedPage(self.page, Deadline(30)))
        self.assertFalse(self.calls)

    def test_an_expired_page_cannot_be_reused_with_a_fresh_context_wrapper(self):
        expired = BudgetedPage(self.page, Deadline(0))
        with self.assertRaises(CaseTimeout):
            self.subject.context.new_cdp_session(expired)
        self.assertFalse(self.calls)
