"""Exercise the hosted browser worker's actual fixture setup, not a shaped context double."""
import errno
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import MagicMock, patch

import yaml
from qa_ui_auto import runner
from qa_ui_auto.fixtures import html_system_handoff as handoff
from qa_ui_auto.fixtures.html_network_test import check_reserved_port
from qa_ui_auto.steps import StepError

CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"


class BrowserFixtureScope(unittest.TestCase):
    def run_to_setup_boundary(self, declared):
        source = yaml.safe_load(next(CASES.glob("TC-BROWSER-008-*.yaml")).read_text())
        source["fixtures"] = declared
        browser = MagicMock()
        browser.pages = [MagicMock()]
        browser.pages[0].url = "about:blank"
        browser.pages[0].content.return_value = "<html></html>"
        browser.pages[0].evaluate.return_value = None
        def before_first_ui_action(ctx, _args):
            self.assertIsInstance(ctx.fixtures, tuple)
            self.assertEqual(tuple(declared), ctx.fixtures)
            self.reserved = ctx.file_open_inactive_proxy
            self.assertEqual(self.reserved.getsockname(), ("127.0.0.1", int(ctx.values["file_open_inactive_port"])))
            check_reserved_port(self.reserved)
            raise StepError("observed fixture boundary before first application action")
        with tempfile.TemporaryDirectory() as tmp, patch.object(runner, "_browser_context", return_value=browser), \
            patch.dict(runner.STEP_REGISTRY, {"open": before_first_ui_action}), \
            patch.object(handoff, "native_isolation_env", side_effect=AssertionError("browser touched native state")):
            return runner._run_browser_case_inner({
                "case": source, "worker_id": 0, "report_root": tmp,
                "cfg": {"app": {"mode": "browser", "base_url": "http://localhost:1420"}},
                "env": {},
            })

    def assert_original_fixture_boundary(self):
        source = yaml.safe_load(next(CASES.glob("TC-BROWSER-008-*.yaml")).read_text())
        result = self.run_to_setup_boundary(source["fixtures"])
        self.assertEqual(result["status"], "failed")  # intentional probe; never evidence that case passed
        self.assertEqual(result["failure"]["message"], "observed fixture boundary before first application action")
        self.assertEqual((result["failure"]["step_index"], result["failure"]["verb"]), (1, "open"))
        self.assertIn("fixtures_sec", result["timings"])
        self.assertEqual(self.reserved.fileno(), -1)

    def test_original_fixture_chain_reaches_step_one_without_native_setup(self):
        self.assert_original_fixture_boundary()

    def test_original_fixture_chain_when_darwin_rejects_acceptconn(self):
        # Only the option query is unavailable. Exercise accept and teardown on the real socket.
        with patch.object(socket.socket, "getsockopt",
                          side_effect=OSError(errno.ENOPROTOOPT, "Protocol not available")) as probe:
            self.assert_original_fixture_boundary()
            probe.assert_called_once_with(socket.SOL_SOCKET, socket.SO_ACCEPTCONN)

    def test_missing_or_out_of_order_reset_is_refused_before_ui_and_os(self):
        # Frozen HTML cases now seed the offline profile at file_open_files.
        # Check both guards independently and the first failing guard in a chain.
        offline = "RuntimeError: Offline HTML is restricted to a reset, isolated QA profile"
        handoff_error = "RuntimeError: System handoff evidence requires the registered isolated HTML case"
        for names, expected in ((["file_open_files", "html_system_handoff"], offline),
                                (["file_open_files", "reset_db", "html_system_handoff"], offline),
                                (["html_system_handoff"], handoff_error),
                                (["html_system_handoff", "reset_db"], handoff_error)):
            with self.subTest(names=names):
                result = self.run_to_setup_boundary(names)
                self.assertEqual(result["status"], "failed")
                self.assertEqual((result["failure"]["step_index"], result["failure"]["verb"]), (0, "<setup>"))
                self.assertEqual(result["failure"]["message"], expected)
