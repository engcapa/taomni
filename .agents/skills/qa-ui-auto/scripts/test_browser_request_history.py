"""Cross-window counts stay exact after the observing page changes."""
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from qa_ui_auto.browser_probes import assert_browser_requests_browser
from qa_ui_auto.steps import StepContext, StepError
from qa_ui_auto.window_context import browser_switch


class Window:
    def __init__(self, context, location="http://localhost:5000/"):
        self.context, self.url, self.closed = context, location, False
        self.requests = []
        self.epoch = 1
        self.observations = 0
        context.pages.append(self)

    def evaluate(self, expression):
        self.observations += 1
        if "performance.timeOrigin" in expression:
            return {"epoch": self.epoch, "requests": list(self.requests)}
        return list(self.requests)

    def locator(self, selector):
        return SimpleNamespace(first=SimpleNamespace(click=self.close), count=lambda: 1)

    def bring_to_front(self):
        pass

    def close(self):
        self.closed = True
        self.context.pages.remove(self)

    def is_closed(self):
        return self.closed


class RequestHistoryTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.context = SimpleNamespace(pages=[])
        self.main = Window(self.context)
        self.child = Window(self.context, self.main.url + "#browser=child")
        self.ctx = StepContext(self.main, "TC-BROWSER-009", Path(directory.name),
                               {"app": {"base_url": self.main.url}}, {})
        self.entry = {"url": "http://127.0.0.1:17321/b", "ts": 42}

    def expect(self, n):
        return assert_browser_requests_browser(self.ctx, {"path": "/b", "count": n, "timeout_sec": 0.01})

    def test_closing_the_only_requesting_page_does_not_erase_its_observation(self):
        self.child.requests.append(self.entry)
        self.ctx.page = self.child
        self.expect(1)
        self.expect(1)
        browser_switch(self.ctx, {"selector": "main", "close_with": "return"})
        self.assertIs(self.ctx.page, self.main)
        self.expect(1)
        self.main.requests.append(self.entry)
        with self.assertRaisesRegex(StepError, "observed 2"):
            self.expect(1)
        self.expect(2)

    def test_close_samples_the_source_again_and_keeps_duplicate_entries(self):
        self.ctx.page = self.child
        self.child.requests.append(self.entry)
        self.expect(1)
        self.child.requests.append(self.entry)
        browser_switch(self.ctx, {"selector": "main", "close_with": "return"})
        self.expect(2)

    def test_budget_wrappers_refer_to_the_same_page_and_context_across_switches(self):
        from qa_ui_auto.deadline import BudgetedPage, Deadline
        self.context._impl_obj = object()
        self.ctx.page = BudgetedPage(self.child, Deadline(10))
        self.child.requests.append(self.entry)
        self.expect(1)
        self.expect(1)
        browser_switch(self.ctx, {"selector": "main", "close_with": "return"})
        self.expect(1)

    def test_same_timestamp_and_url_in_two_live_windows_count_twice(self):
        self.child.requests.append(self.entry)
        self.main.requests.append(self.entry)
        self.expect(2)
        self.ctx.page = self.child
        self.expect(2)
        self.main.epoch += 1
        self.expect(3)

    def test_unrelated_origins_and_other_runs_do_not_contribute(self):
        other = Window(self.context, "http://other.invalid/")
        other.requests.append(self.entry)
        self.main.requests.append(self.entry)
        self.expect(1)
        self.assertEqual(other.observations, 0)
        self.ctx.page = Window(SimpleNamespace(pages=[]))
        with self.assertRaisesRegex(StepError, "context"):
            self.expect(1)

    def test_truncation_and_unavailable_projections_cannot_prove_zero(self):
        self.main.requests.append(self.entry)
        self.expect(1)
        self.main.requests.clear()
        with self.assertRaisesRegex(StepError, "rewritten"):
            self.expect(1)
        self.main.requests = [self.entry] * 256
        with self.assertRaisesRegex(StepError, "capacity"):
            self.expect(256)
        self.main.requests = [{"other": "missing"}]
        with self.assertRaisesRegex(StepError, "malformed"):
            self.expect(1)
