"""Exercise cleanup through the real browser worker with isolated fixture owners."""
import tempfile
import unittest
from unittest.mock import MagicMock, patch

from qa_ui_auto import runner
from qa_ui_auto.fixtures import Fixture, FixtureSkip
from qa_ui_auto.steps import StepError


class BrowserFixtureCleanup(unittest.TestCase):
    def run_case(self, *, setup_error=None, step_error=None, cleanup_error=None):
        events = []
        browser = MagicMock()
        browser.pages = [MagicMock()]
        browser.pages[0].url = "about:blank"
        browser.pages[0].content.return_value = "<html></html>"
        browser.pages[0].evaluate.return_value = None
        browser.close.side_effect = lambda: events.append("closed")
        owner = []

        def fixture(name):
            def setup(ctx):
                events.append("setup-" + name)
                if not owner:
                    owner.append(ctx)
                self.assertIs(owner[0], ctx)
                if name == "three" and setup_error:
                    raise setup_error

            def teardown(ctx):
                self.assertIs(owner[0], ctx)
                events.append("cleanup-" + name)
                if name == "two" and cleanup_error:
                    raise cleanup_error

            return Fixture(name, setup, teardown)

        def step(ctx, _args):
            self.assertIs(owner[0], ctx)
            events.append("step")
            if step_error:
                raise step_error

        source = {"id": "TC-BV2-005", "title": "cleanup", "steps": [{"open": "http://localhost:1420"}],
                  "fixtures": ["one", "two", "three"], "tags": [], "covers": [], "modes": ["browser"]}
        with tempfile.TemporaryDirectory() as tmp, patch.object(runner, "_browser_context", return_value=browser), \
                patch.dict(runner.STEP_REGISTRY, {"open": step}), patch.object(runner, "get_fixture", fixture):
            result = runner._run_browser_case_inner({
                "case": source, "worker_id": 0, "report_root": tmp,
                "cfg": {"app": {"mode": "browser", "base_url": "http://localhost:1420"}}, "env": {},
            })
        return events, result

    def test_all_successful_setups_unwind_before_closing_the_page(self):
        events, result = self.run_case()
        self.assertEqual(events, ["setup-one", "setup-two", "setup-three", "step",
                                  "cleanup-three", "cleanup-two", "cleanup-one", "closed"])
        self.assertEqual(result["status"], "passed")
        self.assertEqual(result["fixtures_closed"], ["three", "two", "one"])
        self.assertIn("fixture_cleanup_sec", result["timings"])

    def test_skip_or_setup_failure_releases_every_completed_fixture(self):
        for error, status in ((FixtureSkip("unavailable"), "skipped"), (StepError("failed"), "failed")):
            with self.subTest(status=status):
                events, result = self.run_case(setup_error=error)
                self.assertEqual(events, ["setup-one", "setup-two", "setup-three",
                                          "cleanup-two", "cleanup-one", "closed"])
                self.assertEqual(result["status"], status)
                self.assertEqual(result["fixtures_closed"], ["two", "one"])

    def test_cleanup_error_fails_a_pass_without_leaking_or_losing_the_other_releases(self):
        events, result = self.run_case(cleanup_error=OSError("private-fixture-value"))
        self.assertEqual(events[-4:], ["cleanup-three", "cleanup-two", "cleanup-one", "closed"])
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["failure"]["verb"], "<fixture-cleanup>")
        self.assertEqual(result["failure"]["artifacts"]["trace"], "TC-BV2-005/trace.zip")
        self.assertEqual(result["fixture_cleanup_errors"], [{"fixture": "two", "error": "OSError"}])
        self.assertNotIn("private-fixture-value", str(result))

    def test_primary_failure_survives_cleanup_failure(self):
        events, result = self.run_case(step_error=StepError("failed at step"),
                                       cleanup_error=OSError("private-fixture-value"))
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["failure"]["message"], "failed at step")
        self.assertEqual(result["failure"]["step_index"], 1)
        self.assertEqual(result["fixtures_closed"], ["three", "one"])
        self.assertEqual(result["fixture_cleanup_errors"], [{"fixture": "two", "error": "OSError"}])
        self.assertEqual(events[-1], "closed")

    def test_cleanup_errors_are_fatal_even_after_a_skipped_setup(self):
        _, result = self.run_case(setup_error=FixtureSkip("disabled"), cleanup_error=ValueError())
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["failure"]["verb"], "<fixture-cleanup>")
        self.assertIn("disabled", result["fixtures_skipped"])
